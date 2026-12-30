//! `#[export]` functions: what C can call (spec §15.5, T-0083).
//!
//! A library's C surface is its `#[export]` functions and nothing else. Each is written in the
//! header C reads, so its name must be free in C and C++, and each of its types one C has a
//! spelling for. What has none is refused here, at the signature, rather than given one a
//! caller would have to guess at. A struct crosses by value or through a pointer and may hold
//! anything Dazzle lays out itself: the header writes that layout out.

use std::collections::HashSet;

use dz_diag::codes;
use dz_project::cname;
use dz_resolve::{Resolution, SymbolId, SymbolKind};
use dz_span::Span;

use crate::ty::Ty;
use crate::{Ctx, FnDecl, FnSig, Item, ItemKind, ItemSig, TypeTable, Vis};

/// Why C cannot take a type, and what to write instead.
struct Refused {
    why: String,
    help: &'static str,
}

fn refused(why: impl Into<String>, help: &'static str) -> Result<(), Refused> {
    Err(Refused { why: why.into(), help })
}

const BY_STRUCT: &str = "put it in a struct of the library's and pass a pointer to that, or \
                         pass its parts (spec §15.5)";

impl Ctx<'_> {
    /// An `#[export]` function's signature, once every struct's fields are known. One C can
    /// call goes to [`TypeTable::exports`]; anything else is one error for each thing C has
    /// no way to say.
    pub(crate) fn check_export(&mut self, item: &Item) {
        let ItemKind::Fn(f) = &item.kind else { return };
        if !item.attrs.iter().any(|a| a.name.name == "export") {
            return;
        }
        let Some(sym) = self.res.lookup_own(self.module, self.file, &f.name.name) else { return };
        let Some(ItemSig::Fn(sig)) = self.table.get(sym) else { return };
        let sig = sig.clone();
        let before = self.diags.error_count();
        self.export_shape(item, f, &sig);
        if sig.generics.is_empty() {
            for p in &sig.params {
                if let Err(r) = self.c_type(&p.ty) {
                    self.no_c_type(&p.ty, p.ty_span.unwrap_or(f.name.span), r);
                }
            }
            if !matches!(sig.ret, Ty::Void | Ty::Never) {
                if let Err(r) = self.c_type(&sig.ret) {
                    self.no_c_type(&sig.ret, sig.ret_span.unwrap_or(f.name.span), r);
                }
            }
        }
        if self.diags.error_count() == before {
            self.table.exports.push(sym);
        }
    }

    /// Everything about an export but its types: that it is one plain function with a body,
    /// and that its name is one C can link.
    fn export_shape(&mut self, item: &Item, f: &FnDecl, sig: &FnSig) {
        let name = f.name.name.clone();
        let is = |w: &str| item.attrs.iter().any(|a| a.name.name == w);
        let bad = if !sig.generics.is_empty() {
            Some((
                "it is generic",
                "C has no type parameters: export a function for each type C needs, which \
                 calls this one",
            ))
        } else if sig.fallible {
            Some((
                "it may fail",
                "C has no `!->`: handle the failure in the exported function, and return a \
                 `bool`, an enum or a struct that says what happened",
            ))
        } else if f.body.is_none() || f.is_extern {
            Some(("it has no body", "export a Dazzle function that calls it"))
        } else if name.contains("::") {
            // A name made by lifting it out of the body it was written in (D-0172).
            Some((
                "it is declared inside a function",
                "only code in that function can name it: move it to the module",
            ))
        } else if name == dz_ast::EVENT_START {
            Some((
                "`on start` is the library's setup",
                "the init function the build generates runs it once: C calls that (spec §15.5)",
            ))
        } else if is("test") || is("bench") {
            Some(("it is run by `dz`", "a library is built without its tests and benchmarks"))
        } else {
            None
        };
        if let Some((why, help)) = bad {
            self.error_help(
                codes::EXPORT_NOT_C,
                f.name.span,
                format!("`{name}` cannot be exported to C: {why}"),
                "not a function C can call",
                help,
            );
            return;
        }
        if let Some(why) = self.name_taken(&name) {
            self.error_help(
                codes::EXPORT_NOT_C,
                f.name.span,
                format!("C cannot call a function named `{name}`"),
                why,
                "an exported function keeps its name in C, where every library's share one \
                 space: start it with the library's own, as `engine_update` does (spec §15.5)",
            );
        }
    }

    /// Why no C function of the library's may be called `name`.
    fn name_taken(&self, name: &str) -> Option<String> {
        if let Some(why) = cname::refused(name) {
            return Some(why.to_owned());
        }
        let module = self.ws.module(self.module);
        let (init, shutdown) = module.setup_names();
        if name == init || name == shutdown {
            return Some("the library's own init or shutdown has this name".to_owned());
        }
        // A type of the library's is `engine_World` in the header, and an enum's variant
        // `engine_Kind_Red`.
        for s in &self.res.symbols {
            let ty = format!("{}_{}", self.ws.module(s.module).name.replace("::", "_"), s.name);
            let is_type = matches!(
                s.kind,
                SymbolKind::Struct | SymbolKind::Union | SymbolKind::Enum | SymbolKind::Trait
            );
            if is_type
                && (name == ty || s.kind == SymbolKind::Enum && name.starts_with(&format!("{ty}_")))
            {
                return Some(format!("the header names the type `{}` so", s.name));
            }
        }
        let c = format!("::{name}");
        self.ws
            .modules()
            .filter_map(|m| m.foreign.as_ref().map(|f| (m, f)))
            .find(|(_, f)| f.header.decls.iter().any(|d| d.cpp == c))
            .map(|(m, _)| format!("the C library `{}` declares this name", m.name))
    }

    fn no_c_type(&mut self, ty: &Ty, at: Span, r: Refused) {
        let shown = self.name_of(ty);
        self.error_help(
            codes::EXPORT_NOT_C,
            at,
            format!("`{shown}` cannot cross to C"),
            r.why,
            r.help,
        );
    }

    /// Whether C can be given a `ty`, or give one: what an exported signature may say.
    fn c_type(&self, ty: &Ty) -> Result<(), Refused> {
        match ty {
            // Already reported.
            Ty::Error => Ok(()),
            Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) => Ok(()),
            Ty::CStr | Ty::ConstCStr | Ty::RawCStr => Ok(()),
            Ty::Ptr { inner, .. } | Ty::Ref { inner, .. } => self.pointee(inner),
            // One that is a pointer in C, null for none (spec §15.2).
            Ty::Optional(inner)
                if matches!(
                    **inner,
                    Ty::Ref { .. } | Ty::CStr | Ty::ConstCStr | Ty::Fn { view: false, .. }
                ) =>
            {
                self.c_type(inner)
            }
            Ty::Optional(_) => refused(
                "C has no optional",
                "return a `bool` and write the value through a `&mut`, or use a value that \
                 means none (spec §15.5)",
            ),
            Ty::Fn { params, ret, view: false, .. } => {
                for p in params {
                    self.callback_type(p)?;
                }
                if matches!(**ret, Ty::Void) {
                    Ok(())
                } else {
                    self.callback_type(ret)
                }
            }
            Ty::Fn { .. } => refused(
                "a closure is two words, which no C function pointer is",
                "take a plain `fn(…)`, and a `^mut void` for what it needs (spec §15.5)",
            ),
            Ty::Named { sym, args } => self.named(*sym, args),
            Ty::Str | Ty::ConstStr => refused(
                "a `str` is a pointer and a length",
                "take a `&cstr`, or a `^u8` and a `usize` (spec §15.5)",
            ),
            Ty::Slice { .. } | Ty::ConstSlice(_) => refused(
                "a slice is a pointer and a length",
                "take a `^T` and a `usize`, and make the slice inside (spec §15.5)",
            ),
            Ty::Array { .. } => refused("C passes no array by value", BY_STRUCT),
            Ty::OwnPtr { .. } => refused(
                "C cannot say who releases it",
                "pass a `^T`, and export the function that releases it (spec §15.5)",
            ),
            _ => refused("C has no type for it", BY_STRUCT),
        }
    }

    /// What an exported pointer may point at: anything C can name, and nothing, `^void`.
    fn pointee(&self, inner: &Ty) -> Result<(), Refused> {
        match inner {
            Ty::Void => Ok(()),
            Ty::Array { .. } => refused(
                "C has no pointer to a whole array",
                "take a `^T` to its first element, and its length (spec §15.5)",
            ),
            Ty::Named { sym, .. } if self.res.symbol(*sym).kind == SymbolKind::Trait => refused(
                "a trait object is Dazzle's own",
                "export a function for each method C needs (spec §15.5)",
            ),
            _ => self.c_type(inner),
        }
    }

    /// A function type C and Dazzle both call through, so its values must have one form in
    /// both: a result that owns memory is passed where to put it, which C knows nothing of
    /// (spec §14.6).
    fn callback_type(&self, ty: &Ty) -> Result<(), Refused> {
        self.c_type(ty)?;
        match ty {
            Ty::Named { sym, args } if !self.is_plain(*sym, args) => refused(
                "a callback's struct holds only what C can name",
                "pass a pointer to it (spec §15.5)",
            ),
            _ => Ok(()),
        }
    }

    fn named(&self, sym: SymbolId, args: &[Ty]) -> Result<(), Refused> {
        let s = self.res.symbol(sym);
        if self.ws.module(s.module).foreign.is_some() {
            return refused(
                "it is another C library's type, which the generated header does not include",
                "pass a `^void`, or a struct of the library's own (spec §15.5)",
            );
        }
        match self.table.get(sym) {
            Some(ItemSig::Enum { .. }) => Ok(()),
            Some(ItemSig::Union { .. }) => {
                refused("C has no union that knows its variant", BY_STRUCT)
            }
            Some(ItemSig::Struct(_)) if !args.is_empty() || self.table.is_generic(sym) => {
                refused("a generic type has no name in C", BY_STRUCT)
            }
            Some(ItemSig::Struct(_)) if self.table.is_view_struct(sym) => refused(
                "a `view struct` borrows, which C cannot keep to",
                "pass the values it views (spec §15.5)",
            ),
            // One of the standard library's own is its business inside: `String`, `File`.
            Some(ItemSig::Struct(_))
                if s.module == self.res.prelude && !self.is_plain(sym, args) =>
            {
                refused("what it holds is the standard library's own", BY_STRUCT)
            }
            Some(ItemSig::Struct(_)) => match self.holds_foreign(sym) {
                Some(what) => refused(
                    format!("it holds `{what}`, another C library's type"),
                    "the generated header does not include that library's: hold a pointer to it \
                     (spec §15.5)",
                ),
                None => Ok(()),
            },
            _ => refused("C has no type for it", BY_STRUCT),
        }
    }

    /// Whether every field of a struct is one C can name, all the way down.
    fn is_plain(&self, sym: SymbolId, args: &[Ty]) -> bool {
        let Some(ItemSig::Struct(s)) = self.table.get(sym) else { return true };
        let own = self.res.symbol(sym).module == self.res.prelude;
        self.table.drop_impl(sym).is_none()
            && s.drop.is_none()
            && s.fields.iter().zip(self.table.field_types(sym, args, &s.fields)).all(|(f, t)| {
                let mut t = &t;
                while let Ty::Array { elem, .. } = t {
                    t = elem;
                }
                (!own || f.vis == Vis::Public)
                    && match t {
                        Ty::Named { sym, args } => {
                            self.named(*sym, args).is_ok() && self.is_plain(*sym, args)
                        }
                        // Not followed: what is behind it may hold the struct again.
                        Ty::Ptr { .. } | Ty::Ref { .. } => true,
                        t => self.c_type(t).is_ok(),
                    }
            })
    }

    /// The name of a type an imported header declares that struct `sym` holds by value, which
    /// the generated header would have to lay out.
    fn holds_foreign(&self, sym: SymbolId) -> Option<String> {
        let mut seen: Vec<Ty> = Vec::new();
        let mut todo = vec![Ty::plain(sym)];
        while let Some(t) = todo.pop() {
            if seen.contains(&t) {
                continue;
            }
            seen.push(t.clone());
            if let Ty::Named { sym, .. } = &t {
                let s = self.res.symbol(*sym);
                if self.ws.module(s.module).foreign.is_some() {
                    return Some(s.name.clone());
                }
            }
            held(&self.table, &t, false, &mut todo);
        }
        None
    }
}

/// What a value of `t` holds: its fields, an array's elements, an optional's value; with
/// `behind`, what its pointers point at too.
fn held(table: &TypeTable, t: &Ty, behind: bool, out: &mut Vec<Ty>) {
    match t {
        Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } | Ty::Ref { inner, .. } if behind => {
            out.push((**inner).clone());
        }
        Ty::Slice { elem, .. } | Ty::ConstSlice(elem) if behind => out.push((**elem).clone()),
        Ty::Optional(inner) | Ty::Range(inner) | Ty::Array { elem: inner, .. } => {
            out.push((**inner).clone())
        }
        Ty::Tuple(ts) => out.extend(ts.iter().cloned()),
        Ty::Named { sym, args } => match table.get(*sym) {
            Some(ItemSig::Struct(s)) => out.extend(table.field_types(*sym, args, &s.fields)),
            Some(ItemSig::Union { variants, .. }) => {
                for v in variants {
                    out.extend(table.payload_types(*sym, args, v));
                    out.extend(v.carries.map(Ty::plain));
                }
            }
            _ => {}
        },
        _ => {}
    }
}

/// The structs that cross the C surface of `exports`: those a signature names, by value or
/// through a pointer, and every one they hold, through their own pointers too. The standard
/// library's are left out: its layouts are every program's, not one library's.
pub fn crossing(table: &TypeTable, res: &Resolution, exports: &[SymbolId]) -> HashSet<SymbolId> {
    let mut todo: Vec<Ty> = Vec::new();
    for e in exports {
        if let Some(ItemSig::Fn(sig)) = table.get(*e) {
            todo.extend(sig.params.iter().map(|p| p.ty.clone()));
            todo.push(sig.ret.clone());
        }
    }
    let mut seen: Vec<Ty> = Vec::new();
    let mut out = HashSet::new();
    while let Some(t) = todo.pop() {
        if seen.contains(&t) {
            continue;
        }
        seen.push(t.clone());
        if let Ty::Named { sym, .. } = &t {
            if matches!(table.get(*sym), Some(ItemSig::Struct(_)))
                && res.symbol(*sym).module != res.prelude
            {
                out.insert(*sym);
            }
        }
        if let Ty::Fn { params, ret, .. } = &t {
            todo.extend(params.iter().cloned());
            todo.push((**ret).clone());
        }
        held(table, &t, true, &mut todo);
    }
    out
}
