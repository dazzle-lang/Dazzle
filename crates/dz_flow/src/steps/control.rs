//! What goes one way or another: `if`, `if let`, `switch`, `or`, `&&`, a formatting macro's
//! block, and `return`.

use dz_hir::ty::Ty;
use dz_hir::{Arm, BlockId as HirBlock, ExprId, ExprKind, LocalId, OrClause};

use super::lower::{Dest, Exit, Lower, Place};
use super::types::{self, is_view};
use super::{Case, Ending, Given, Made, NameId, NameKind, Op, Path, Step, Terminator};

impl Lower<'_> {
    /// Lowers `e`, one of [`Self::is_control`]'s, whose value goes to `dest`.
    pub fn flow(&mut self, e: ExprId, dest: &Dest) {
        let body = self.body;
        match &body.expr(e).kind {
            ExprKind::Block(b) => self.block_into(*b, dest),
            ExprKind::If { cond, then, else_branch } => {
                let c = self.value(*cond);
                let (yes, no, after) = (self.new_block(), self.new_block(), self.new_block());
                self.end(Terminator::Branch { on: Some(c), yes, no });
                self.start(yes);
                self.block_into(*then, dest);
                self.go(after);
                self.start(no);
                if let Some(b) = else_branch {
                    self.block_into(*b, dest);
                }
                self.go(after);
                self.start(after);
            }
            ExprKind::IfLet { binding, operand, then, else_branch } => {
                // A handle's guard lives as long as the `if let` (spec §14.5).
                let guarded = matches!(body.expr(*operand).kind, ExprKind::Guarded { .. });
                if guarded {
                    self.open(None);
                }
                self.if_let(*binding, *operand, *then, *else_branch, dest);
                if guarded {
                    self.close();
                }
            }
            ExprKind::Switch { subject, arms, default } => {
                self.switch(*subject, arms, *default, dest);
            }
            ExprKind::Or { operand, clause } => self.or(*operand, clause, dest),
            ExprKind::Formatted { args, params, body: inner } => {
                let tys: Vec<Ty> = params.iter().map(|p| self.body.local(*p).ty.clone()).collect();
                let vals = self.in_order(e, args, |i| tys.get(i).cloned());
                self.open(None);
                for (p, v) in params.iter().zip(vals) {
                    let n = self.local(*p);
                    self.store(n, v);
                    self.holds(n);
                }
                let outer = std::mem::replace(&mut self.in_format, true);
                self.block_into(*inner, dest);
                self.in_format = outer;
                self.close();
            }
            _ => unreachable!("`is_control` lists what comes here"),
        }
    }

    /// `a && b` where `and`, or `a || b`: what `b` makes ends right after its answer.
    pub fn short_circuit(
        &mut self,
        and: bool,
        lhs: ExprId,
        rhs: ExprId,
        want: Option<NameId>,
    ) -> NameId {
        let a = self.value(lhs);
        let to = want.unwrap_or_else(|| self.bare(Ty::Bool));
        let (more, known, after) = (self.new_block(), self.new_block(), self.new_block());
        let (yes, no) = if and { (more, known) } else { (known, more) };
        self.end(Terminator::Branch { on: Some(a), yes, no });
        self.start(more);
        self.branch(|l| {
            let v = l.value_to(rhs, Some(to));
            l.store(to, v);
        });
        self.go(after);
        self.start(known);
        let answer = self.literal(&Ty::Bool, None);
        self.store(to, answer);
        self.go(after);
        self.start(after);
        to
    }

    /// The local `l` made of what is at `p`, a `ty`: a reference to it, a copy, or the thing
    /// itself, `moved` out. Its scope ends it.
    pub fn bind(&mut self, l: LocalId, p: Place, ty: &Ty, moved: bool) {
        let n = self.local(l);
        let to = self.name_ty(n).clone();
        if !p.memory && self.is_lent(ty, &to) {
            let mutable = matches!(to, Ty::Ref { mutable: true, .. });
            self.borrow(Some(n), to, p.path, mutable);
        } else {
            let same = *ty == to;
            let v = self.read_place(p, ty, same.then_some(n), moved);
            let v = self.coerce(v, ty, &to, Some(n));
            self.store(n, v);
        }
        self.holds(n);
    }

    fn if_let(
        &mut self,
        binding: LocalId,
        operand: ExprId,
        then: HirBlock,
        else_branch: Option<HirBlock>,
        dest: &Dest,
    ) {
        let ty = self.ty(operand).clone();
        let p = self.place(operand);
        let made = self.is_made(&p);
        let (on, held) = self.what_may_be(p, &ty);
        let (yes, no, after) = (self.new_block(), self.new_block(), self.new_block());
        let cases = vec![(Case::Holds, yes), (Case::Empty, no)];
        self.end(Terminator::Switch { on: on.path.clone(), cases });
        self.start(yes);
        self.branch(|l| {
            l.open(None);
            match &held {
                Some((step, t)) => {
                    l.bind(binding, on.clone().then(step.clone()), t, made);
                }
                None => l.bind_pointer(binding, on.clone(), &ty),
            }
            l.block_into(then, dest);
            l.close();
        });
        self.go(after);
        self.start(no);
        self.nothing_in(&on, made && held.is_some());
        if let Some(b) = else_branch {
            self.block_into(b, dest);
        }
        self.go(after);
        self.start(after);
    }

    /// `if let v = p` of a pointer: the pointer itself, known not to be null, or a copy of what
    /// it points at.
    fn bind_pointer(&mut self, binding: LocalId, p: Place, ty: &Ty) {
        let to = self.body.local(binding).ty.clone();
        if types::is_pointer(&to) || types::is_c_text(&to) || types::lends_view(&to) {
            self.bind(binding, p, ty, false);
        } else {
            let (p, t) = self.through(p, ty);
            self.bind(binding, p, &t, false);
        }
    }

    /// The place that may hold a value, at `p`, a `ty`, or behind it, and the step to that
    /// value and its type; no step for a pointer, which is its own.
    fn what_may_be(&mut self, p: Place, ty: &Ty) -> (Place, Option<(Step, Ty)>) {
        let (mut p, mut t) = (p, ty.clone());
        while matches!(t, Ty::Ref { .. }) {
            (p, t) = self.through_one(p, &t);
        }
        let held = match &t {
            Ty::Optional(inner) => Some((Step::Some, (**inner).clone())),
            Ty::Fallible(inner) => Some((Step::Ok, (**inner).clone())),
            Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr | Ty::Error => None,
            _ => {
                self.unknown("an `or` or an `if let` on what always holds a value");
                None
            }
        };
        (p, held)
    }

    /// Whether what is at `p` was made for whoever asked, who may take it apart.
    pub fn is_made(&self, p: &Place) -> bool {
        // What a call that may fail gave is only ever in a name to be asked how it went.
        let name = &self.out.names[p.path.root.index()];
        p.path.steps.is_empty()
            && (name.kind == NameKind::Temp || matches!(name.ty, Ty::Fallible(_)))
    }

    /// What the optional or the call's result at `p` holds. Of one that was `made` here nothing is
    /// left, however plain what it held is.
    fn taken_from(
        &mut self,
        p: &Place,
        step: &Step,
        ty: &Ty,
        want: Option<NameId>,
        made: bool,
    ) -> NameId {
        let p = p.clone().then(step.clone());
        if made && self.out.names[p.path.root.index()].owns {
            return self.read(want, ty, p.path, true);
        }
        self.read_place(p, ty, want, made)
    }

    /// On the way where the optional at `p` holds nothing: there is nothing to drop.
    fn nothing_in(&mut self, p: &Place, made: bool) {
        if made && self.out.names[p.path.root.index()].owns {
            self.op(Op::End { place: p.path.clone(), how: Ending::Gone, maybe: false });
        }
    }

    // --- switch ------------------------------------------------------------------------

    fn switch(&mut self, subject: ExprId, arms: &[Arm], default: Option<HirBlock>, dest: &Dest) {
        let ty = self.ty(subject).clone();
        let (on, t) = if is_view(ty.peeled_refs()) {
            // A text is compared as the view, wherever it is kept.
            let v = self.view_value(subject, None);
            (Place::of(v), ty.peeled_refs().clone())
        } else {
            let p = self.place(subject);
            let (mut p, mut t) = (p, ty);
            while matches!(t, Ty::Ref { .. }) {
                (p, t) = self.through_one(p, &t);
            }
            (p, t)
        };
        let after = self.new_block();
        let mut cases = Vec::new();
        let mut bodies = Vec::new();
        for arm in arms {
            let b = self.new_block();
            cases.extend(arm.variants.iter().map(|v| (Case::Variant(*v), b)));
            cases.extend(arm.values.iter().map(|v| (Case::Value(*v), b)));
            bodies.push(b);
        }
        let on_variants = arms.iter().any(|a| !a.variants.is_empty());
        let other = match default {
            Some(_) => Some(self.new_block()),
            // Every variant has its case; a number none of them is goes on after.
            None if on_variants => None,
            None => Some(after),
        };
        cases.extend(other.map(|b| (Case::Else, b)));
        self.end(Terminator::Switch { on: on.path.clone(), cases });
        for (arm, b) in arms.iter().zip(bodies) {
            self.start(b);
            self.branch(|l| {
                l.open(None);
                if let (Some(b), Some(&v)) = (arm.binding, arm.variants.first()) {
                    let step = Step::Payload(v);
                    let held = l.type_after(&t, &step);
                    l.bind(b, on.clone().then(step), &held, false);
                }
                l.block_into(arm.body, dest);
                l.close();
            });
            self.go(after);
        }
        if let (Some(b), Some(other)) = (default, other) {
            self.start(other);
            self.block_into(b, dest);
            self.go(after);
        }
        self.start(after);
    }

    // --- or ----------------------------------------------------------------------------

    fn or(&mut self, operand: ExprId, clause: &OrClause, dest: &Dest) {
        let ty = self.ty(operand).clone();
        let p = self.place(operand);
        let made = self.is_made(&p);
        let (on, held) = self.what_may_be(p, &ty);
        let ignored = matches!(clause, OrClause::Ignore);
        let (good, bad, after) = (self.new_block(), self.new_block(), self.new_block());
        let cases = vec![(Case::Holds, good), (Case::Empty, bad)];
        self.end(Terminator::Switch { on: on.path.clone(), cases });

        self.start(good);
        self.branch(|l| match &held {
            Some((step, t)) => {
                if ignored || matches!(t, Ty::Void) {
                    if made {
                        l.end_name(on.path.root, Ending::Drop);
                    }
                    return;
                }
                let want = match dest {
                    Dest::Into(n, to) if to == t => Some(*n),
                    _ => None,
                };
                let v = l.taken_from(&on, step, t, want, made);
                l.put(dest, v, t);
            }
            None => {
                if !ignored {
                    let v = l.read_place(on.clone(), &ty, None, false);
                    l.put(dest, v, &ty);
                }
            }
        });
        self.go(after);

        self.start(bad);
        self.branch(|l| l.failed(clause, &on, &held, made, dest));
        self.go(after);
        self.start(after);
    }

    /// What the clause does with the failure at `on`: an error owns its message, so one the
    /// clause neither binds nor passes on is dropped where it starts.
    fn failed(
        &mut self,
        clause: &OrClause,
        on: &Place,
        held: &Option<(Step, Ty)>,
        made: bool,
        dest: &Dest,
    ) {
        let error = matches!(held, Some((Step::Ok, _))) && made;
        if !error {
            self.nothing_in(on, made);
        }
        let at_error = on.clone().then(Step::Error);
        match clause {
            OrClause::Value(v) => {
                let leaves = matches!(self.ty(*v), Ty::Never);
                let passes = matches!(self.body.expr(*v).kind, ExprKind::Return(None));
                if error && passes && self.fallible {
                    let ty = self.error_ty();
                    let err = self.read_place(at_error, &ty, None, true);
                    self.return_error(err);
                    return;
                }
                if error {
                    self.end_name(on.path.root, Ending::Drop);
                }
                self.value_into(*v, if leaves { &Dest::None } else { dest });
            }
            OrClause::Block { binding, body } => {
                self.open(None);
                match binding {
                    Some(b) if error => {
                        let ty = self.error_ty();
                        self.bind(*b, at_error, &ty, true);
                    }
                    Some(b) => {
                        self.unknown("an error bound where nothing gives one");
                        self.local(*b);
                    }
                    None if error => self.end_name(on.path.root, Ending::Drop),
                    None => {}
                }
                self.stmts(*body, dest);
                self.close();
            }
            OrClause::Ignore => {
                if error {
                    self.end_name(on.path.root, Ending::Drop);
                }
            }
            OrClause::Unreachable => self.end(Terminator::Stop),
        }
    }

    // --- return ------------------------------------------------------------------------

    /// The type of what the caller is handed: the value, or how the call went.
    fn handed(&self) -> Ty {
        match self.fallible {
            true => Ty::fallible(self.ret.clone()),
            false => self.ret.clone(),
        }
    }

    /// `return e`, or `return`.
    pub fn return_value(&mut self, value: Option<ExprId>) {
        let Some(e) = value else {
            // `or return` in a body that gives a `T?` gives `none` (spec §9.5).
            if !self.fallible && self.ctor_self.is_none() && matches!(self.ret, Ty::Optional(_)) {
                let none = self.literal(&self.ret.clone(), None);
                self.leave(0, 0);
                self.end(Terminator::Return(Some(none)));
                return;
            }
            self.finish_return();
            return;
        };
        let ty = self.ty(e).clone();
        if matches!(ty, Ty::Void | Ty::Never) {
            self.value(e);
            if self.block.is_some() {
                self.finish_return();
            }
            return;
        }
        if let (Ty::Fallible(given), true) = (&ty, self.fallible) {
            let failed = matches!(**given, Ty::Never);
            if failed || **given == self.ret {
                // `return error(…)` is the failure; `return g()` is however `g` went.
                let r = self.bare(self.handed());
                let v = self.value_to(e, Some(r));
                self.store(r, v);
                self.leave_with(r);
                return;
            }
            let v = self.value(e);
            self.return_passed(v, given);
            return;
        }
        let ret = self.ret.clone();
        let r = self.bare(ret.clone());
        let v = if self.leaves_whole(e) {
            let same = ty == ret;
            let v = self.moved(e, same.then_some(r));
            self.hand_over(e);
            self.coerce(v, &ty, &ret, Some(r))
        } else {
            self.value_as(e, &ret, Some(r))
        };
        self.store(r, v);
        self.leave_ok(r);
    }

    /// A `defer` still to run may read the local a `return` moved out, where it was (T-0945).
    fn hand_over(&mut self, e: ExprId) {
        let ExprKind::Local(l) = self.body.expr(e).kind else { return };
        if self.scopes.iter().any(|s| s.exits.iter().any(|x| matches!(x, Exit::Defer(_)))) {
            let n = self.local(l);
            self.out.names[n.index()].handed = true;
        }
    }

    /// A local returned is moved out, with no `move` written (spec §6.4).
    fn leaves_whole(&self, e: ExprId) -> bool {
        matches!(self.body.expr(e).kind, ExprKind::Local(l) if !self.parts.contains_key(&l))
            && !self.body.is_clone(e)
            && !self.plain(self.ty(e))
    }

    /// The same of a value already made.
    pub fn return_name(&mut self, v: NameId, from: &Ty) {
        if let (Ty::Fallible(given), true) = (from, self.fallible) {
            if !matches!(**given, Ty::Never) && **given != self.ret {
                self.return_passed(v, given);
            } else {
                let r = self.bare(self.handed());
                self.store(r, v);
                self.leave_with(r);
            }
            return;
        }
        let ret = self.ret.clone();
        let r = self.bare(ret.clone());
        let v = self.coerce(v, from, &ret, Some(r));
        self.store(r, v);
        self.leave_ok(r);
    }

    /// `v`, what another call that may fail gave, holding a `given`: its failure is this body's,
    /// and its value this body's success (spec §9.5).
    fn return_passed(&mut self, v: NameId, given: &Ty) {
        let (good, bad) = (self.new_block(), self.new_block());
        let cases = vec![(Case::Holds, good), (Case::Empty, bad)];
        self.end(Terminator::Switch { on: Path::of(v), cases });
        self.start(good);
        if matches!(given, Ty::Void) {
            self.finish_return();
        } else {
            let part = self.taken_from(&Place::of(v), &Step::Ok, given, None, true);
            self.return_name(part, given);
        }
        self.start(bad);
        let ty = self.error_ty();
        let err = self.read_place(Place::of(v).then(Step::Error), &ty, None, true);
        self.return_error(err);
    }

    fn return_error(&mut self, err: NameId) {
        let r = self.bare(self.handed());
        let parts = vec![(Some(Step::Error), Given::Value(err))];
        self.op(Op::Make { to: r, what: Made::Error, parts });
        self.leave_with(r);
    }

    fn leave_ok(&mut self, r: NameId) {
        if !self.fallible {
            self.leave_with(r);
            return;
        }
        let ok = self.bare(self.handed());
        let parts = vec![(Some(Step::Ok), Given::Value(r))];
        self.op(Op::Make { to: ok, what: Made::Ok, parts });
        self.leave_with(ok);
    }

    fn leave_with(&mut self, r: NameId) {
        self.leave(0, 0);
        self.end(Terminator::Return(Some(r)));
    }

    /// A return with nothing written to give.
    pub fn finish_return(&mut self) {
        self.leave(0, 0);
        if self.block.is_none() {
            return;
        }
        if let Some(this) = self.ctor_self {
            let ty = self.name_ty(this).clone();
            let r = self.bare(ty.clone());
            self.op(Op::Read { to: r, place: Path::of(this), moved: true });
            if self.fallible {
                self.leave_ok(r);
            } else {
                self.end(Terminator::Return(Some(r)));
            }
            return;
        }
        if self.fallible {
            let r = self.bare(self.handed());
            self.op(Op::Make { to: r, what: Made::Ok, parts: Vec::new() });
            self.end(Terminator::Return(Some(r)));
            return;
        }
        self.end(Terminator::Return(None));
    }
}
