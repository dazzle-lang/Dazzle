//! A value that would hold itself (spec §7.3, T-0818): `struct Node { next: Node? }`. A field is
//! stored in the value it is a field of, so such a type has no size, and every question about
//! what a type holds would go round for ever.
//!
//! It is asked once every signature of a layer is known and before anything else asks what a type
//! holds, and what the field that closes the circle is of is made the error type, so nothing after
//! it goes round.

use std::collections::HashMap;

use dz_diag::{codes, Diagnostic};
use dz_hir::ty::Ty;
use dz_resolve::SymbolId;
use dz_span::Span;

use crate::{Ctx, FieldSig, ItemSig};

/// How often a generic type may hold a larger instance of itself before it is taken to do so for
/// ever, as `struct Tree<T> { below: Tree<[2]T>? }` does.
const GROWS: usize = 8;

/// The instances of each type, or of a union's variant, seen to hold none of themselves.
type Done = HashMap<(SymbolId, Option<usize>), Vec<Vec<Ty>>>;

/// One field on the way from a type to what it holds.
#[derive(Clone)]
struct Step {
    /// The type the field is in: a struct, a union or one of a union's variants.
    ty: Ty,
    sym: SymbolId,
    /// A union's variant.
    variant: Option<usize>,
    /// Which field, or `None` for the struct a bare variant carries.
    field: Option<usize>,
}

impl Ctx<'_> {
    /// Reports each type of `syms` that holds itself.
    pub(crate) fn check_containment(&mut self, mut syms: Vec<SymbolId>) {
        // By number, so a circle is reported where it starts in the source, every run.
        syms.sort_by_key(|s| s.0);
        let mut done = Done::new();
        for sym in syms {
            let args = self.table.type_params(sym).iter().map(|p| Ty::Param(p.param.clone()));
            let ty = Ty::Named { sym, args: args.collect() };
            while let Some(circle) = self.circle(&ty, &mut Vec::new(), &mut done) {
                if !self.report_circle(&circle) {
                    break;
                }
            }
        }
    }

    /// The fields that lead from a type `ty` holds back to that type, if any do. `done` is the
    /// types already seen to hold none.
    fn circle(&self, ty: &Ty, path: &mut Vec<Step>, done: &mut Done) -> Option<Vec<Step>> {
        let (sym, args, only) = match ty {
            Ty::Optional(inner) | Ty::Fallible(inner) | Ty::Array { elem: inner, .. } => {
                return self.circle(inner, path, done);
            }
            Ty::Tuple(parts) => return parts.iter().find_map(|t| self.circle(t, path, done)),
            Ty::SelfTy => {
                let of = path.last()?.ty.clone();
                return self.circle(&of, path, done);
            }
            Ty::Named { sym, args } => (*sym, args, None),
            Ty::Variant(sym, i, args) => (*sym, args, Some(*i)),
            _ => return None,
        };
        // A C or C++ type's compiler has given it a size.
        let seen = done.get(&(sym, only)).is_some_and(|seen| seen.contains(args));
        if seen || self.ws.module(self.res.symbol(sym).module).foreign.is_some() {
            return None;
        }
        if let Some(at) = path.iter().position(|s| s.ty == *ty) {
            return Some(path[at..].to_vec());
        }
        let mut size = parts(ty);
        let mut grown = 0;
        for s in path.iter().rev().filter(|s| s.sym == sym) {
            let smaller = parts(&s.ty);
            if smaller >= size {
                break;
            }
            size = smaller;
            grown += 1;
        }
        if grown >= GROWS {
            let last = path.iter().rposition(|s| s.sym == sym)?;
            return Some(path[last..].to_vec());
        }
        let fields: Vec<(Option<usize>, Option<usize>, Ty)> = match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => {
                let types = self.table.field_types(sym, args, &s.fields);
                types.into_iter().enumerate().map(|(i, t)| (None, Some(i), t)).collect()
            }
            Some(ItemSig::Union { variants, .. }) => {
                let mut out = Vec::new();
                for (v, sig) in variants.iter().enumerate() {
                    if only.is_some_and(|o| o != v) {
                        continue;
                    }
                    let types = self.table.payload_types(sym, args, sig);
                    let own = sig.fields.len();
                    out.extend(
                        (types.into_iter().enumerate())
                            .map(|(i, t)| (Some(v), (i < own).then_some(i), t)),
                    );
                }
                out
            }
            _ => return None,
        };
        for (variant, field, held) in fields {
            path.push(Step { ty: ty.clone(), sym, variant, field });
            let circle = self.circle(&held, path, done);
            path.pop();
            if circle.is_some() {
                return circle;
            }
        }
        done.entry((sym, only)).or_default().push(args.clone());
        None
    }

    /// The field of a [`Step`] as declared, with its type and where it is written.
    fn declared(&self, s: &Step) -> Option<(&FieldSig, &Ty)> {
        let fields = match self.table.get(s.sym)? {
            ItemSig::Struct(sig) => &sig.fields,
            ItemSig::Union { variants, .. } => &variants[s.variant?].fields,
            _ => return None,
        };
        fields.get(s.field?).map(|f| (f, &f.ty))
    }

    /// Says which field to change, and takes it out of the circle. `false` when none could be.
    fn report_circle(&mut self, circle: &[Step]) -> bool {
        // Of `Node { held: Pair<Node> }` the field to change is `Node`'s, not `Pair`'s own
        // `a: T`, which holds whatever it is given.
        let names_it = |s: &&Step| {
            self.declared(s).map_or(true, |(_, ty)| !matches!(innermost(ty), Ty::Param(_)))
        };
        let Some(i) = circle.iter().position(|s| names_it(&s)) else { return false };
        let at = circle[i].clone();
        let next = &circle[(i + 1) % circle.len()].ty;
        let name = self.res.symbol(at.sym).name.clone();
        let (span, sym, label, held) = match self.declared(&at) {
            Some((f, ty)) => (
                f.decl,
                f.declared_in.unwrap_or(at.sym),
                format!("this field is in `{name}`, and `{name}` is in it"),
                if matches!(innermost(ty), Ty::Tuple(_) | Ty::SelfTy) {
                    next
                } else {
                    innermost(ty)
                }
                .clone(),
            ),
            None => (
                self.carried_at(&at),
                at.sym,
                format!("this variant is in `{name}`, and `{name}` is in it"),
                next.clone(),
            ),
        };
        let mut help = format!(
            "a field is stored in the value that has it, so `{name}` would have no size: \
             `Box<{0}>` keeps one elsewhere, or none, and `List<{0}>` any number \
             (spec §7.3)",
            self.name_of(&held)
        );
        if circle.len() > 1 {
            let path: Vec<String> = circle.iter().map(|s| self.shown(s)).collect();
            help.push_str(&format!("\nthe way round is {}", path.join(", then ")));
        }
        let file = self.res.symbol(sym).file;
        self.diags.push(
            Diagnostic::error(codes::HOLDS_ITSELF, format!("`{name}` holds itself"))
                .at(file, span, label)
                .with_help(help),
        );
        self.cut(&at);
        true
    }

    /// `Node.next: Node?`, or `Shape::Many.of: Shape` in a union.
    fn shown(&self, s: &Step) -> String {
        let mut out = self.res.symbol(s.sym).name.clone();
        if let (Some(v), Some(ItemSig::Union { variants, .. })) = (s.variant, self.table.get(s.sym))
        {
            out = format!("{out}::{}", variants[v].name);
        }
        match self.declared(s) {
            Some((f, ty)) => format!("`{out}.{}: {}`", f.name, self.name_of(ty)),
            None => format!("`{out}`"),
        }
    }

    fn carried_at(&self, s: &Step) -> Span {
        match (s.variant, self.table.get(s.sym)) {
            (Some(v), Some(ItemSig::Union { variants, .. })) => variants[v].span,
            _ => self.res.symbol(s.sym).span,
        }
    }

    /// Has the field hold the error type, so nothing after this follows it.
    fn cut(&mut self, s: &Step) {
        match (self.table.sigs.get_mut(&s.sym), s.field) {
            (Some(ItemSig::Struct(sig)), Some(i)) => cut_type(&mut sig.fields[i].ty),
            (Some(ItemSig::Union { variants, .. }), field) => {
                let Some(v) = s.variant else { return };
                match field {
                    Some(i) => cut_type(&mut variants[v].fields[i].ty),
                    None => variants[v].carries = None,
                }
            }
            _ => {}
        }
    }
}

/// What an optional, an array or a tuple of one part is of.
fn innermost(ty: &Ty) -> &Ty {
    match ty {
        Ty::Optional(inner) | Ty::Fallible(inner) | Ty::Array { elem: inner, .. } => {
            innermost(inner)
        }
        _ => ty,
    }
}

/// `Node?` with nothing said of what it is an optional of: it can still be `none`, and left out.
fn cut_type(ty: &mut Ty) {
    *ty = match ty {
        Ty::Optional(_) => Ty::Optional(Ty::Error.into()),
        _ => Ty::Error,
    };
}

/// How many types `ty` is written with, by which one instance is larger than another.
fn parts(ty: &Ty) -> usize {
    1 + match ty {
        Ty::Optional(t)
        | Ty::Fallible(t)
        | Ty::Range(t)
        | Ty::ConstSlice(t)
        | Ty::Array { elem: t, .. }
        | Ty::Slice { elem: t, .. }
        | Ty::Ptr { inner: t, .. }
        | Ty::OwnPtr { inner: t, .. }
        | Ty::Ref { inner: t, .. } => parts(t),
        Ty::Tuple(ts) | Ty::Named { args: ts, .. } | Ty::Variant(_, _, ts) => {
            ts.iter().map(parts).sum()
        }
        _ => 0,
    }
}
