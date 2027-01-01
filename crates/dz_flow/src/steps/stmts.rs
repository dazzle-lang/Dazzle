//! Statements (spec §10).

use dz_ast::AssignOp;
use dz_hir::ty::Ty;
use dz_hir::{ExprId, LocalId, StmtId, StmtKind};

use super::loops::ForStmt;
use super::lower::{Dest, Exit, Lower, Place};
use super::types::{is_view, lends_view};
use super::{Made, Old, Op, Origin, Step};

impl Lower<'_> {
    pub fn stmt(&mut self, id: StmtId) {
        let span = self.body.stmt(id).span;
        self.at(span, Origin::Stmt(id), |l| {
            l.of_a_statement(|l| {
                let mark = l.temps.len();
                l.stmt_here(id);
                l.flush(mark);
            });
        });
    }

    fn stmt_here(&mut self, id: StmtId) {
        let body = self.body;
        match &body.stmt(id).kind {
            StmtKind::Let { local, init } => self.let_stmt(*local, *init),
            StmtKind::LetTuple { locals, init } => self.let_tuple(locals, *init),
            StmtKind::Assign { target, op, value, bind } => {
                self.assign(*target, *op, *value, *bind);
            }
            StmtKind::Expr(e) => self.discard(*e),
            StmtKind::While { cond, body, label, forever: _ } => {
                self.while_loop(*cond, *body, label.as_ref().map(|l| l.id));
            }
            StmtKind::For { bindings, subject, body, shape, label, parallel, one_of, .. } => {
                self.for_loop(&ForStmt {
                    bindings,
                    subject: *subject,
                    body: *body,
                    shape: *shape,
                    label: label.as_ref().map(|l| l.id),
                    parallel: *parallel,
                    one_of: one_of.is_some(),
                });
            }
            // Where its scope ends, however it ends (spec §10.5).
            StmtKind::Defer(s) => {
                if let Some(scope) = self.scopes.last_mut() {
                    scope.exits.push(Exit::Defer(*s));
                }
            }
            StmtKind::Parallel { calls, results, .. } => self.parallel(calls, results),
            StmtKind::Item(_) | StmtKind::Error => {}
        }
    }

    fn let_stmt(&mut self, local: Option<LocalId>, init: Option<ExprId>) {
        let Some(l) = local else {
            if let Some(e) = init {
                self.discard(e);
            }
            return;
        };
        let n = self.local(l);
        let ty = self.name_ty(n).clone();
        match init {
            Some(e) => self.value_into(e, &Dest::Into(n, ty)),
            None => {
                let v = self.default_value(&ty, Some(n));
                self.store(n, v);
            }
        }
        self.holds(n);
    }

    /// `let (a, b) = pair`: each part is its name's, and the statement drops the rest. Through a
    /// reference the tuple stays where it is.
    fn let_tuple(&mut self, locals: &[Option<LocalId>], init: ExprId) {
        let ty = self.ty(init).clone();
        let v = self.value(init);
        let taken = !matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. });
        let (at, whole) = self.through(Place::of(v), &ty);
        let parts = match whole {
            Ty::Tuple(parts) => parts,
            _ => Vec::new(),
        };
        for (i, l) in locals.iter().enumerate() {
            let Some(l) = l else { continue };
            let part = parts.get(i).cloned().unwrap_or(Ty::Error);
            self.bind(*l, at.clone().then(Step::Part(i)), &part, taken);
        }
    }

    /// The value, then the place it goes to, for `+=` as for `=`; the old value ends once the
    /// new one is there (spec §6.6).
    fn assign(&mut self, target: ExprId, op: AssignOp, value: ExprId, bind: bool) {
        let ty = self.ty(target).clone();
        // Assigning to a `&mut T` writes what it refers to, unless a view struct's constructor
        // binds its field (spec §5.2, §6.7); where that is a reference and one is given, it is
        // that reference that is written (T-0916).
        let given_ref = matches!(self.ty(value), Ty::Ref { .. });
        // An optional one that a `&` of another type converts to is as that reference is (T-1405).
        let holds_ref = match (&ty, self.ty(value)) {
            (Ty::Ref { mutable: true, inner }, given) => match &**inner {
                Ty::Ref { .. } => true,
                Ty::Optional(_) => !matches!(given, Ty::Ref { inner: g, .. } if g == inner),
                t => is_view(t),
            },
            _ => false,
        };
        let through = matches!(ty, Ty::Ref { .. }) && (!given_ref || holds_ref) && !bind;
        let into = match &ty {
            Ty::Ref { inner, .. } if through && given_ref => (**inner).clone(),
            _ if through => ty.peeled_refs().clone(),
            _ => ty.clone(),
        };
        let v = match op {
            AssignOp::Assign => self.value_as(value, &into, None),
            _ => self.value(value),
        };
        if self.block.is_none() {
            return;
        }
        let mut p = self.place(target);
        if through && !lends_view(&ty) {
            p = match given_ref {
                true => self.through_one(p, &ty).0,
                false => self.through(p, &ty).0,
            };
        }
        let v = match op {
            AssignOp::Assign => v,
            _ => {
                let was = self.read_place(p.clone(), &into, None, false);
                let made = self.temp(into);
                self.make(made, Made::Operator, &[was, v]);
                made
            }
        };
        // A constructor's opening assignment builds the field: nothing was there.
        let old = if self.opening.contains(&target) { Old::None } else { Old::Value };
        self.op(Op::Write { place: p.path, value: v, old });
    }
}
