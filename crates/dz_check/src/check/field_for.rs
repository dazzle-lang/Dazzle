//! `#for f: Bound in T::fields { … }` (spec §13.6, D-0197): a block written once per field
//! of a type, and checked once, here, for all of them.
//!
//! Which fields there are is known only in an instance, so the block is checked as a generic
//! body is (§8.1): `f::Type` is a type parameter with the bound the loop writes, and `x[f]`
//! is a place of that type. It goes into the tree as a loop that may run any number of times,
//! which is what the passes after this one have to hold it to; `dz_mono` writes the copies,
//! and checks there what only an instance can answer.

use std::collections::HashMap;
use std::sync::Arc;

use dz_ast::{Expr, ExprKind, FieldForStmt, Ident, Path, PathSegment};
use dz_diag::codes;
use dz_hir as hir;
use dz_span::Span;

use super::{Body, Local, Slot};
use crate::build::Checked;
use crate::ty::{self, IntTy, Ty};

/// What a body calls the type of the field `f`: the one name in scope a program cannot write
/// as one word.
fn type_name_of(f: &str) -> String {
    format!("{f}::Type")
}

/// A `#for`'s field, while its block is checked.
#[derive(Clone)]
pub(super) struct FieldVar {
    pub(super) name: String,
    /// The type whose fields the loop goes over.
    pub(super) over: Ty,
    /// `f::Type`.
    pub(super) param: ty::Param,
}

impl Body<'_, '_> {
    pub(super) fn field_for(&mut self, f: &FieldForStmt) -> hir::StmtKind {
        let lowered = self.cx.lower_type(&f.ty);
        let over = self.subst(&lowered);
        if let Some(why) = self.cx.table.fields_not_walked(&over) {
            let shown = self.cx.name_of(&over);
            self.cx.error_help(
                codes::NO_FIELDS_TO_WALK,
                f.ty.span,
                format!("`#for` goes over a struct's fields, and `{shown}` is {}", why.what),
                "no fields to go over",
                why.help,
            );
        }
        let id = self.field_vars.len() as u32;
        // A bound on `f::Type` is applied to it, as `T: Mul` means `T: Mul<T>`.
        let bare = Ty::Param(ty::Param::field(id, &f.name.name, false, Arc::from([])));
        let bounds: Vec<ty::TraitRef> =
            f.bounds.iter().filter_map(|b| self.cx.trait_bound(b, &bare)).collect();
        // A field may be a view only where the type holding it may be one. A trait's `Self`
        // may be too, but its body is not told so: a view's field is refused there.
        let view = self.cx.table.stored_as_view(&over);
        let param = ty::Param::field(id, &f.name.name, view, bounds.clone().into());
        self.field_vars.push(FieldVar {
            name: f.name.name.clone(),
            over: over.clone(),
            param: param.clone(),
        });

        let span = f.ty.span.to(f.fields);
        let kind = hir::ExprKind::Fields { over, field: param.clone(), bounds, name: f.name.span };
        let cond = self.hir.expr(span, Ty::Bool, kind).id;

        self.push();
        self.new_env();
        if let Some(scope) = self.scopes.last_mut() {
            let local = Local { ty: Ty::Error, mutable: false, slot: Slot::Field(id as usize) };
            scope.insert(f.name.name.clone(), local);
        }
        let names = HashMap::from([
            (f.name.name.clone(), Ty::Param(param.clone())),
            (type_name_of(&f.name.name), Ty::Param(param)),
        ]);
        self.cx.param_scopes.push(names);
        let (body, label, _) = self.loop_body(None, |b| {
            if let Some(frame) = b.loops.last_mut() {
                frame.fields = true;
            }
            b.block(&f.body, None).id
        });
        self.cx.param_scopes.pop();
        self.pop();
        hir::StmtKind::While { cond, body, label, forever: false }
    }

    /// The `#for` field `e` names, when it is nothing but one's name.
    pub(super) fn field_var(&self, e: &Expr) -> Option<FieldVar> {
        let ExprKind::Path(p) = &e.kind else { return None };
        let [seg] = p.segments.as_slice() else { return None };
        match self.local(&seg.name.name)?.slot {
            Slot::Field(i) => self.field_vars.get(i).cloned(),
            _ => None,
        }
    }

    /// `x[f]`: the field `f` of `x`, a place as `x` is one.
    pub(super) fn field_read(&mut self, e: &Expr, base: &Expr, index: &Expr) -> Option<Checked> {
        let f = self.field_var(index)?;
        let reached_into = std::mem::replace(&mut self.reaching_into, true);
        let b = self.expr(base, None);
        self.reaching_into = reached_into;
        if b.ty.is_error() || f.over.is_error() {
            return Some(self.mk(e, Ty::Error, hir::ExprKind::Error));
        }
        if *b.ty.peeled_refs() != f.over {
            let (found, over) = (self.cx.name_of(&b.ty), self.cx.name_of(&f.over));
            let name = &f.name;
            self.cx.error_help(
                codes::BAD_FIELD_USE,
                base.span,
                format!("`{name}` is a field of `{over}`, and this is `{found}`"),
                format!("not `{over}`"),
                format!(
                    "`x[{name}]` reads the field from a value of the type the `#for` goes over, \
                     or a reference to one (spec §13.6)"
                ),
            );
            return Some(self.mk(e, Ty::Error, hir::ExprKind::Error));
        }
        let at = hir::ExprKind::FieldIndex(f.param.id);
        let i = self.mk(index, Ty::Int(IntTy::Usize), at);
        let kind = hir::ExprKind::Index { base: b.id, index: i.id };
        Some(self.mk(e, Ty::Param(f.param), kind))
    }

    /// `f.name()`, and what else is written as a method of the field.
    pub(super) fn field_call(
        &mut self,
        e: &Expr,
        base: &Expr,
        name: &Ident,
        args: &[Expr],
        expected: Option<&Ty>,
    ) -> Option<Checked> {
        let f = self.field_var(base)?;
        if name.name == "name" && args.is_empty() {
            // Typed as the literal it becomes is.
            let ty = if self.wants_const_str(expected) { Ty::ConstStr } else { Ty::Str };
            return Some(self.mk(e, ty, hir::ExprKind::FieldName(f.param.id)));
        }
        self.bad_field_use(
            name.span,
            format!("`{}` answers only `name()`", f.name),
            "not something a field is asked",
            &f,
        );
        for a in args {
            self.expr(a, None);
        }
        Some(self.mk(e, Ty::Error, hir::ExprKind::Error))
    }

    /// `f` alone, which stands for no value.
    pub(super) fn field_alone(&mut self, e: &Expr, i: usize) -> Checked {
        let f = self.field_vars[i].clone();
        self.bad_field_use(
            e.span,
            format!("`{}` is a field, not a value", f.name),
            "a value is wanted here",
            &f,
        );
        self.mk(e, Ty::Error, hir::ExprKind::Error)
    }

    fn bad_field_use(&mut self, span: Span, message: String, label: &str, f: &FieldVar) {
        let (n, over) = (&f.name, self.cx.name_of(&f.over));
        self.cx.error_help(
            codes::BAD_FIELD_USE,
            span,
            message,
            label,
            format!(
                "`x[{n}]` is the field in a value `x` of type `{over}`; `{n}.name()` is its name \
                 and `{n}::Type` its type (spec §13.6)"
            ),
        );
    }

    /// `f::Type::zero` with `f::Type` as its one first segment, as the parameter is named in
    /// scope; `None` for any other path.
    pub(super) fn field_type_path(&self, p: &Path) -> Option<Path> {
        self.cx.field_type_path(p)
    }
}

impl crate::Ctx<'_> {
    /// `p` with `f::Type` made one segment, where `f` is a `#for`'s field in scope.
    pub(crate) fn field_type_path(&self, p: &Path) -> Option<Path> {
        let [f, ty, rest @ ..] = p.segments.as_slice() else { return None };
        if ty.name.name != "Type" || !ty.generics.is_empty() {
            return None;
        }
        let name = type_name_of(&f.name.name);
        self.param_in_scope(&name)?;
        let span = f.span.to(ty.span);
        let mut segments =
            vec![PathSegment { span, name: Ident::new(span, name), generics: Vec::new() }];
        segments.extend(rest.iter().cloned());
        Some(Path { span: p.span, segments })
    }

    /// `f` or `f::Other` where a type is wanted, `f` being a `#for`'s field: said once, here.
    pub(crate) fn not_a_field_type(&mut self, p: &Path, param: &ty::Param, span: Span) -> Ty {
        let (f, ty) = (&p.segments[0].name.name, &param.name);
        let shown: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let shown = shown.join("::");
        self.error_help(
            codes::BAD_FIELD_USE,
            span,
            format!("`{shown}` is not a type"),
            "a type is wanted here",
            format!(
                "`{f}` is a field of the `#for` around this, and its type is `{ty}` (spec §13.6)"
            ),
        );
        Ty::Error
    }
}
