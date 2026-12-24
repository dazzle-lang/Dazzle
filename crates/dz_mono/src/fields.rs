//! `#for f in T::fields` in a body whose `T` is known: the fields it goes over, and what only
//! that body can answer (spec §13.6, D-0197).
//!
//! The loop's block was checked once, where it is written, against the bounds the loop gives
//! its field's type. What is left for an instance is whether the type is a struct, whether
//! this body may name each of its fields, and whether each field's type is what the loop asks
//! for. Each is one error, at the loop, naming the field, with the field and what asked for
//! the instance beside it.

use dz_check::{FieldSig, TraitRef, TypeTable};
use dz_diag::{codes, Diagnostic, Label};
use dz_hir::ty::{self, Ty};
use dz_hir::unroll::{self, FieldLoop, LoopField};
use dz_hir::{Body, BodyOwner};
use dz_project::ModuleId;
use dz_resolve::{Resolution, SymbolId};
use dz_span::{FileId, Span};
use std::collections::HashMap;

pub(crate) struct Fields<'a> {
    pub(crate) res: &'a Resolution,
    pub(crate) table: &'a TypeTable,
}

/// Who a body is written for: whose fields it may name (spec §4).
struct Reader {
    /// The type whose methods the body is one of, an implementation's included where it is
    /// written in the type's own module (spec §7.6).
    within: Option<SymbolId>,
    module: Option<ModuleId>,
    /// `impl Serialize for User` for a default it takes, where the error is told.
    imp: Option<(FileId, Span)>,
}

impl Fields<'_> {
    /// `body` with every `#for` whose type is known written out, in it and in its closures,
    /// and what is wrong with the fields of one. `at` is what asked for the instance.
    pub(crate) fn unrolled(
        &self,
        body: &Body,
        at: Option<(FileId, Span)>,
    ) -> (Body, Vec<Diagnostic>) {
        let reader = self.reader(body);
        let mut out = body.clone();
        let mut said = Vec::new();
        self.unroll(&mut out, &reader, at, &mut said);
        (out, said)
    }

    fn unroll(
        &self,
        b: &mut Body,
        reader: &Reader,
        at: Option<(FileId, Span)>,
        said: &mut Vec<Diagnostic>,
    ) {
        while let Some(l) = b.field_loop() {
            // A template's own body, which no instance is made of.
            if l.over.has_params() {
                break;
            }
            let fields = self.fields(b.file, &l, reader, at, said);
            unroll::unroll(b, &l, &fields, &|t| self.table.subst_with(t, &HashMap::new(), None));
        }
        for c in &mut b.closures {
            self.unroll(c, reader, at, said);
        }
    }

    /// The fields `l` goes over: none of them where one is refused, so that nothing after
    /// this meets a copy that does not hold.
    fn fields(
        &self,
        file: FileId,
        l: &FieldLoop,
        reader: &Reader,
        at: Option<(FileId, Span)>,
        said: &mut Vec<Diagnostic>,
    ) -> Vec<LoopField> {
        let shown = dz_check::type_name(self.res, &l.over);
        let mut tell = |d: Diagnostic| {
            let d = match reader.imp.or(at) {
                Some((f, s)) if f != file || !overlaps(s, l.span) => {
                    let why = if reader.imp.is_some() {
                        format!("`{shown}` takes this default here")
                    } else {
                        format!("asked for with `{shown}` here")
                    };
                    d.with_label(Label::secondary(f, s, why))
                }
                _ => d,
            };
            // A loop in a loop is written out once for each of the outer one's fields.
            if !said.iter().any(|x| x.message == d.message && x.primary_span() == d.primary_span())
            {
                said.push(d);
            }
        };
        if let Some(why) = self.table.fields_not_walked(&l.over) {
            let help = match reader.imp {
                Some(_) => format!(
                    "{}; or write the method in this `impl`, which is then used in place of the \
                     trait's default (spec §7.6)",
                    why.help
                ),
                None => why.help,
            };
            tell(
                Diagnostic::error(
                    codes::NO_FIELDS_TO_WALK,
                    format!("`#for` goes over a struct's fields, and `{shown}` is {}", why.what),
                )
                .at(file, l.span, format!("the type is `{shown}`"))
                .with_help(help),
            );
            return Vec::new();
        }
        let Ty::Named { sym, args } = &l.over else { return Vec::new() };
        let Some(sig) = self.table.struct_sig(*sym) else { return Vec::new() };
        let types = self.table.field_types(*sym, args, &sig.fields);
        let mut out = Vec::with_capacity(types.len());
        // One error for each thing wrong, however many fields it is wrong of: ten `f32` fields
        // are one missing `impl`.
        let mut refused: Vec<((SymbolId, Option<Ty>), Diagnostic)> = Vec::new();
        for (index, (f, t)) in sig.fields.iter().zip(types).enumerate() {
            let declarer = self.table.field_declarer(*sym, &f.name);
            let named = format!("{}::{}", self.res.symbol(declarer).name, f.name);
            let (what, first, d) = if !self.visible(declarer, f, reader) {
                let d = self.hidden(file, l, f, declarer, &named, reader);
                ((declarer, None), "declared here".to_owned(), d)
            } else if let Some(d) = self.misses(file, l, &t, &named) {
                let is = format!("its type is `{}`", dz_check::type_name(self.res, &t));
                ((*sym, Some(t)), is, d)
            } else {
                out.push(LoopField { index, name: f.name.clone(), ty: t });
                continue;
            };
            let here =
                |says: String| Label::secondary(self.res.symbol(declarer).file, f.span, says);
            match refused.iter_mut().find(|(w, _)| *w == what) {
                Some(((_, of), said)) => {
                    let too = if of.is_some() { "and so is" } else { "nor" };
                    said.labels.push(here(format!("{too} `{named}`")))
                }
                None => refused.push((what, d.with_label(here(first)))),
            }
        }
        if refused.is_empty() {
            return out;
        }
        refused.into_iter().for_each(|(_, d)| tell(d));
        Vec::new()
    }

    /// What `l` asks of a field's type that `t` has not, if anything.
    fn misses(&self, file: FileId, l: &FieldLoop, t: &Ty, named: &str) -> Option<Diagnostic> {
        let shown = dz_check::type_name(self.res, t);
        if !l.field.view && self.table.stored_as_view(t) {
            return Some(
                Diagnostic::error(
                    codes::REF_IN_FIELD,
                    format!("`{named}` {}, which this `#for` cannot take", {
                        self.table.stored_view_word(t)
                    }),
                )
                .at(file, l.span, "its block may store a field's value")
                .with_help(
                    "a view lives only where a reference does, and the block is checked once for \
                     every type: write the method by hand for this one, or go over a `view T` \
                     (spec §6.7, §13.6)",
                ),
            );
        }
        let map = HashMap::from([(l.field.id, t.clone())]);
        let wanted = l.bounds.iter().map(|b| TraitRef {
            trait_sym: b.trait_sym,
            args: b.args.iter().map(|a| ty::substitute(a, &map)).collect(),
            span: b.span,
        });
        let missed = wanted.into_iter().find(|b| !self.table.implements(t, b))?;
        let bound = dz_check::trait_ref_name(self.res, self.table, &missed);
        let help = if t.named().is_some() {
            format!("implement it for `{shown}`, `impl {bound} for {shown} {{ … }}`, or write this for the struct by hand (spec §7.6, §13.6)")
        } else {
            format!(
                "implement `{bound}` for it in the module that declares the trait, or write this \
                 for the struct by hand (spec §7.6, §13.6)"
            )
        };
        Some(
            Diagnostic::error(
                codes::FIELD_MISSES_BOUND,
                format!("`{named}` is of type `{shown}`, which does not implement `{bound}`"),
            )
            .at(file, missed.span, "every field's type has to")
            .with_help(help),
        )
    }

    fn hidden(
        &self,
        file: FileId,
        l: &FieldLoop,
        f: &FieldSig,
        declarer: SymbolId,
        named: &str,
        reader: &Reader,
    ) -> Diagnostic {
        let owner = &self.res.symbol(declarer).name;
        let how = match f.vis {
            dz_ast::Vis::Protected => "protected",
            dz_ast::Vis::Module => "`pub(module)`",
            _ => "private",
        };
        let help = if reader.within.is_some_and(|s| self.table.inherits_from(s, declarer)) {
            format!(
                "a type that inherits from `{owner}` does not see it: mark it `protected` to \
                 open it to them, or write this by hand (spec §4, §13.6)"
            )
        } else {
            format!(
                "a `#for` goes over every field or none, so nothing is left out unsaid: mark it \
                 `pub`, or go over the fields in a trait's default method, which an `impl` in \
                 `{owner}`'s own module takes with all of them in reach (spec §4, §13.6)"
            )
        };
        Diagnostic::error(
            codes::FIELD_NOT_VISIBLE,
            format!("`{named}` is {how}, and this `#for` cannot name it"),
        )
        .at(file, l.span, "goes over every field")
        .with_help(help)
    }

    /// Whether `reader` may name the field `f` that `declarer` declares (spec §4): the rule
    /// `check_member_visible` holds a written `x.field` to.
    fn visible(&self, declarer: SymbolId, f: &FieldSig, reader: &Reader) -> bool {
        if reader.within == Some(declarer) {
            return true;
        }
        match f.vis {
            dz_ast::Vis::Public => true,
            dz_ast::Vis::Protected => {
                reader.within.is_some_and(|s| self.table.inherits_from(s, declarer))
            }
            dz_ast::Vis::Module => reader.module == Some(self.res.symbol(declarer).module),
            dz_ast::Vis::Private => false,
        }
    }

    fn reader(&self, body: &Body) -> Reader {
        let module = self.res.module_of_file(body.file);
        let mut owner = body.checked_as();
        while let BodyOwner::Closure { parent, .. } = owner {
            owner = parent;
        }
        match owner {
            BodyOwner::ImplMethod { imp, .. } => {
                // A default reads the type as the `impl` that takes it does, whatever module
                // the trait is in: it stands for a method written there.
                let imp = &self.table.impls()[*imp as usize];
                let sym = match &imp.self_ty {
                    Ty::Named { sym, .. } => Some(*sym),
                    _ => None,
                };
                let within = sym.filter(|s| self.res.symbol(*s).module == imp.module);
                let taken = (body.file != imp.file || !overlaps(body.span, imp.block_span))
                    .then_some((imp.file, imp.span));
                Reader { within, module: Some(imp.module), imp: taken }
            }
            BodyOwner::Method { owner, .. }
            | BodyOwner::Ctor { owner, .. }
            | BodyOwner::Copy(owner)
            | BodyOwner::Drop(owner) => Reader { within: Some(*owner), module, imp: None },
            _ => Reader { within: None, module, imp: None },
        }
    }
}

fn overlaps(a: Span, b: Span) -> bool {
    a.start < b.end && b.start < a.end
}
