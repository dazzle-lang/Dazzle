//! `parallel for … into all`: what each thread made, merged once every pass has ended
//! (spec §22.3, D-0289).
//!
//! It is written out here, as loops and calls of `std`'s that the later phases know:
//!
//! ```text
//! let walk = units.iter()                               // what the loop goes over, once
//! let ranges = parallel_ranges(walk.passes(), at_most)  // one for each thread
//! let mut parts = merge_parts(ranges)
//! parallel for part, &mut slot in parts.indexed() {
//!     let mut all: Totals                               // the thread's own
//!     for &u in range `part` of `ranges` of walk { … }  // the body the program wrote
//!     merge_keep(slot, all)
//! }
//! merge_into(&mut all, parts)
//! ```
//!
//! So each thread adds to a local of its own, and the ownership check reads what the loop does as it
//! reads any loop. The inner `for` says in `one_of` which range of its passes it walks.
//!
//! The pass function that the C backend makes of a `parallel for` tells what is the pass's own by
//! spans, so a name made before the outer loop has the span of the word `parallel`, which is outside it.

use dz_ast::{BinaryOp, Expr, ExprKind, ForStmt};
use dz_diag::codes;
use dz_hir::ty::IntTy;
use dz_hir::{self as hir, ExprId, LocalId, LocalKind, StmtId};
use dz_resolve::SymbolKind;
use dz_span::Span;

use super::{Body, Checked};
use crate::ty::Ty;
use crate::TraitRef;

/// What an `into` names, before what the loop goes over is known.
pub(super) struct Asked {
    target: Checked,
    of: Ty,
    /// What is made before the threads start.
    before: Vec<StmtId>,
}

/// A `parallel for … into` whose body is still to be checked.
pub(super) struct Into {
    before: Vec<StmtId>,
    /// What the inner loop goes over, and which range of its passes.
    pub(super) walked: ExprId,
    pub(super) one_of: (ExprId, ExprId),
    /// Everything from here on is a thread's own.
    pub(super) first_local: usize,
    /// The locals of the outer loop, and what it goes over.
    bindings: Vec<Option<LocalId>>,
    parts: ExprId,
    /// The thread's own, its `let`, and the call that puts it in its slot.
    own: LocalId,
    own_let: StmtId,
    keep: StmtId,
    after: StmtId,
}

fn usize_ty() -> Ty {
    Ty::Int(IntTy::Usize)
}

impl Body<'_, '_> {
    /// The type of what `into` names, where the loop can be: it has a default, which each thread
    /// starts with, and says how two are made one.
    fn gather_type(&mut self, all: &Expr) -> Option<(Checked, Ty)> {
        let found = self.expr(all, None);
        let t = self.subst(found.ty.peeled_refs());
        if t.is_wildcard() {
            return None;
        }
        self.require_mutable(all);
        let shown = self.cx.name_of(&t);
        let merge = self.cx.prelude_trait("Merge")?;
        if !self.satisfies(&t, &TraitRef { trait_sym: merge, args: Vec::new(), span: all.span }) {
            let help = if t.is_numeric() || matches!(t, Ty::Bool | Ty::Char) {
                format!(
                    "`{shown}` does not say whether two are added up, or the biggest is kept: put \
                     it in a struct with a `merge` that does, `impl Merge for Totals {{ fn merge(&mut \
                     self, part: Totals) {{ hits += part.hits }} }}` (spec §22.3)"
                )
            } else {
                format!(
                    "say how two are made one: `impl Merge for {shown} {{ fn merge(&mut self, part: \
                     {shown}) {{ … }} }}`, where `part` is what a later part of the passes made \
                     (spec §22.3)"
                )
            };
            self.cx.error_help(
                codes::UNSATISFIED_BOUND,
                all.span,
                format!("`{shown}` does not implement `Merge`"),
                "each thread's is merged into this",
                help,
            );
            return None;
        }
        if self.cx.table.holds_reference(&t) {
            self.cx.error_help(
                codes::REF_FIELD_UNBOUND,
                all.span,
                format!("`{shown}` holds a reference, so it has no defaults"),
                "each thread starts with one of its own, at its defaults",
                "a reference field must refer to something from the start, and a thread's own has \
                 nothing to refer to yet (spec §6.2, §22.3)",
            );
            return None;
        }
        let missing = self.cx.table.missing_default(self.cx.res, &t, self.cx.module, self.self_ty);
        if missing.is_some_and(|m| !matches!(m, crate::NoDefault::Param)) {
            self.cx.error_help(
                codes::NO_DEFAULT_TO_BUILD,
                all.span,
                format!("`{shown}` has no default to build here"),
                "each thread starts with one of its own, at its defaults",
                format!(
                    "give every field of `{shown}` a default, and, where it has constructors, one \
                     that takes no arguments and is visible here (spec §6.2, §22.3)"
                ),
            );
            return None;
        }
        Some((found, t))
    }

    /// A `let` of a name the program cannot write, and the local.
    fn hidden(&mut self, name: &str, value: Checked, mutable: bool, at: Span) -> (LocalId, StmtId) {
        let local = self.hir.local(name, value.ty, mutable, at, LocalKind::Let);
        let kind = hir::StmtKind::Let { local: Some(local), init: Some(value.id) };
        (local, self.hir.stmt(at, kind))
    }

    fn read(&mut self, l: LocalId, at: Span) -> Checked {
        let ty = self.hir.local_ty(l).clone();
        self.hir.expr(at, ty, hir::ExprKind::Local(l))
    }

    fn lent(&mut self, place: Checked, mutable: bool, at: Span) -> Checked {
        let ty = Ty::reference(mutable, place.ty);
        self.hir.expr(at, ty, hir::ExprKind::Ref { mutable, place: place.id, temporary: false })
    }

    /// A call of one of `std`'s own functions.
    fn std_call(
        &mut self,
        name: &str,
        type_args: Vec<Ty>,
        args: Vec<ExprId>,
        ret: Ty,
        at: Span,
    ) -> Checked {
        let Some(sym) = self.cx.prelude_decl(name, SymbolKind::Fn) else {
            return self.hir.expr(at, Ty::Error, hir::ExprKind::Error);
        };
        let callee = hir::Callee::Fn { sym, type_args };
        self.hir.expr(at, ret, hir::ExprKind::Call { callee, args })
    }

    /// The `n` of `parallel(n)` as the runtime takes it: 1 where it is less, and 0 with none.
    fn at_most_passed(&mut self, n: Option<LocalId>, at: Span) -> ExprId {
        let wide = Ty::Int(IntTy::U64);
        let Some(n) = n else { return self.hir.expr(at, wide, hir::ExprKind::Int(0)).id };
        let (asked, zero) = (self.read(n, at), 0);
        let zero = self.hir.expr(at, asked.ty.clone(), hir::ExprKind::Int(zero)).id;
        let is_some = hir::ExprKind::Binary { op: BinaryOp::Gt, lhs: asked.id, rhs: zero };
        let cond = self.hir.expr(at, Ty::Bool, is_some).id;
        let asked = self.read(n, at).id;
        let cast = hir::ExprKind::Cast { operand: asked, explicit: true };
        let some = self.hir.expr(at, wide.clone(), cast).id;
        let one = self.hir.expr(at, wide.clone(), hir::ExprKind::Int(1)).id;
        let mut block = |e: ExprId| {
            let s = self.hir.stmt(at, hir::StmtKind::Expr(e));
            self.hir.block(at, vec![s])
        };
        let (then, other) = (block(some), block(one));
        self.hir.expr(at, wide, hir::ExprKind::If { cond, then, else_branch: Some(other) }).id
    }

    /// What `into` names, where the loop can be.
    pub(super) fn gather_asked(&mut self, all: &Expr) -> Option<Asked> {
        let (target, of) = self.gather_type(all)?;
        Some(Asked { target, of, before: Vec::new() })
    }

    /// What was made for the loop to go over, in a local that is there until it ends.
    pub(super) fn gather_keeps(
        &mut self,
        f: &ForStmt,
        asked: &mut Asked,
        subject: Checked,
    ) -> Checked {
        let is_place = matches!(
            self.hir.kind(subject.id),
            hir::ExprKind::Local(_)
                | hir::ExprKind::Field { .. }
                | hir::ExprKind::TupleIndex { .. }
                | hir::ExprKind::Index { .. }
                | hir::ExprKind::Deref(_)
        );
        if is_place || subject.ty.mentions_error() {
            return subject;
        }
        let at = f.parallel.unwrap_or(f.span);
        let (l, made) = self.hidden("walk·", subject, true, at);
        asked.before.push(made);
        self.read(l, at)
    }

    /// What the loop's `into` makes of it, `subject` being what it goes over, an iterator where that
    /// is a container. The body's own `all` is in scope after it.
    pub(super) fn gather_begins(
        &mut self,
        f: &ForStmt,
        all: &Expr,
        asked: Asked,
        subject: Checked,
        writes: bool,
        at_most: Option<LocalId>,
    ) -> Option<(Into, Ty)> {
        let Asked { target, of: t, mut before } = asked;
        let out = f.parallel.unwrap_or(f.span);
        let inside = all.span;
        if subject.ty.mentions_error() {
            return None;
        }
        // Worked out once: an array stays where it is, and the rest is a view or an iterator.
        let subject = match self.subst(&subject.ty) {
            Ty::Array { .. } => self.lent(subject, writes, out),
            _ => subject,
        };
        let (walked, made) = self.hidden("walked·", subject, true, out);
        before.push(made);
        let walked_ty = self.hir.local_ty(walked).clone();
        let is_iterator = |t: &Ty| matches!(t, Ty::Named { .. } | Ty::Param(_) | Ty::Assoc(_));
        let of = self.read(walked, out);
        let passes = if is_iterator(walked_ty.peeled_refs()) {
            let owner = self.cx.prelude_trait("ParallelIterate")?;
            let name = "passes".to_owned();
            let callee = hir::Callee::Method { recv: of.id, owner, name, method_args: Vec::new() };
            hir::ExprKind::Call { callee, args: Vec::new() }
        } else {
            hir::ExprKind::Len(of.id)
        };
        let passes = self.hir.expr(out, usize_ty(), passes);
        let most = self.at_most_passed(at_most, out);
        let args = vec![passes.id, most];
        let ranges = self.std_call("parallel_ranges", Vec::new(), args, usize_ty(), out);
        let (ranges, made) = self.hidden("ranges·", ranges, false, out);
        before.push(made);

        let list = self.cx.prelude_decl("List", SymbolKind::Struct)?;
        let slot_ty = Ty::optional(t.clone());
        let list = Ty::Named { sym: list, args: vec![slot_ty.clone()] };
        let n = self.read(ranges, out).id;
        let parts = self.std_call("merge_parts", vec![t.clone()], vec![n], list, out);
        let (parts, made) = self.hidden("parts·", parts, true, out);
        before.push(made);
        let of = self.read(parts, out);
        let of = self.lent(of, true, out);
        let here = Expr { span: out, kind: ExprKind::None };
        let parts_walked = self.container_iterator(&here, &of, true)?.id;
        let part = self.hir.local("part·", usize_ty(), false, inside, LocalKind::Let);
        let slot_ty = Ty::reference(true, slot_ty);
        let slot = self.hir.local("slot·", slot_ty, false, inside, LocalKind::Let);

        let whole = match target.ty {
            Ty::Ref { .. } => target,
            _ => self.lent(target, true, out),
        };
        let given = self.read(parts, out).id;
        let args = vec![whole.id, given];
        let merged = self.std_call("merge_into", vec![t.clone()], args, Ty::Void, out);
        let after = self.hir.stmt(out, hir::StmtKind::Expr(merged.id));

        let first_local = self.hir.local_count();
        self.note_main_thread_value(all.span, &t);
        let init = self.default_built(&t, all.span).map(|c| c.id);
        self.note_default_ctors(all.span, &t, 0);
        let own = self.gather_named(all, t.clone())?;
        let own_let = self.hir.stmt(inside, hir::StmtKind::Let { local: Some(own), init });
        let args = vec![self.read(slot, inside).id, self.read(own, inside).id];
        let keep = self.std_call("merge_keep", vec![t], args, Ty::Void, inside);
        let keep = self.hir.stmt(inside, hir::StmtKind::Expr(keep.id));
        let one_of = (self.read(part, inside).id, self.read(ranges, inside).id);
        let inner = self.read(walked, inside);
        let inner = match is_iterator(&walked_ty) {
            true => self.lent(inner, false, inside),
            false => inner,
        };
        let into = Into {
            before,
            walked: inner.id,
            one_of,
            first_local,
            bindings: vec![Some(part), Some(slot)],
            parts: parts_walked,
            own,
            own_let,
            keep,
            after,
        };
        Some((into, walked_ty))
    }

    /// The name of an `into`, in the body: the thread's own.
    pub(super) fn gather_named(&mut self, all: &Expr, t: Ty) -> Option<LocalId> {
        let ExprKind::Path(name) = &all.kind else { return None };
        let name = name.segments.first()?.name.name.clone();
        Some(self.bind(&name, t, true, LocalKind::Let, all.span))
    }

    /// The whole statement, `inner` being the loop over one range.
    pub(super) fn gather_ends(
        &mut self,
        f: &ForStmt,
        into: Into,
        inner: hir::StmtKind,
    ) -> hir::StmtKind {
        let out = f.parallel.unwrap_or(f.span);
        let first = f.bindings.first().map_or(f.body.span, |b| b.span);
        let inside = first.to(f.body.span);
        // What a thread makes is given to another: its type crosses, as an element's does.
        self.parallel_given(into.own, f.into.as_ref().map_or(out, |a| a.span));
        let inner = self.hir.stmt(f.span, inner);
        let body = self.hir.block(inside, vec![into.own_let, inner, into.keep]);
        let outer = self.hir.stmt(
            out,
            hir::StmtKind::For {
                bindings: into.bindings,
                subject: into.parts,
                body,
                shape: hir::ForShape::Indexed,
                label: None,
                parallel: true,
                at_most: None,
                one_of: None,
            },
        );
        let mut all = into.before;
        all.extend([outer, into.after]);
        let block = self.hir.block(f.span, all);
        let whole = self.hir.expr(f.span, Ty::Void, hir::ExprKind::Block(block));
        hir::StmtKind::Expr(whole.id)
    }

    pub(super) fn name_of_into(&self, all: &Expr) -> String {
        match &all.kind {
            ExprKind::Path(p) => p.segments.iter().map(|s| s.name.name.clone()).collect(),
            _ => String::new(),
        }
    }
}
