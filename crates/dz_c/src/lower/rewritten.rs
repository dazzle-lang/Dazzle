//! Whether a place may be given another value while something runs, so that what is read again
//! after it must be read from a copy (spec §7.2, §10.4; T-1395).

use super::*;

/// What runs between two readings of a place.
pub(super) struct Runs {
    exprs: Vec<ExprId>,
    stmts: Vec<StmtId>,
}

impl Runs {
    /// The passes of a loop's body.
    pub(super) fn block(body: &Body, b: BlockId) -> Runs {
        Runs { exprs: hir::walk::block_exprs(body, b), stmts: hir::walk::block_stmts(body, b) }
    }

    /// An expression, and the blocks in it.
    pub(super) fn expr(body: &Body, e: ExprId) -> Runs {
        let exprs = hir::walk::subtree(body, e);
        let blocks = exprs.iter().flat_map(|e| hir::walk::blocks_of(body, *e));
        let stmts = blocks.flat_map(|b| hir::walk::block_stmts(body, b)).collect();
        Runs { exprs, stmts }
    }
}

impl<'g, 'a> Lower<'g, 'a> {
    /// Whether `runs` may write where `subject`, a slice, a range or a pointer, is kept. `for x in
    /// xs { xs = ys }` would else read `ys` from its second pass on, past its end or after it was
    /// freed. Where it is unsure it says so: the copy is a few words.
    pub(super) fn given_another(&self, subject: ExprId, runs: &Runs) -> bool {
        let mut place = subject;
        loop {
            match self.body.expr(place).kind {
                ExprKind::Cast { operand: e, .. } | ExprKind::Ref { place: e, .. } => place = e,
                // `for x in { xs }`: C reads the place its value is.
                ExprKind::Block(b) => match self.tail(b) {
                    Some(e) => place = e,
                    None => return true,
                },
                _ => break,
            }
        }
        // Any other value is in a temporary of its own already.
        if !names_place(self.body, place)
            || matches!(
                self.body.expr(place).kind,
                ExprKind::Const(_) | ExprKind::AssocConst { .. }
            )
        {
            return false;
        }
        // Through a `&mut` of a view, what is read is somewhere else than the reference is.
        let ty = self.ty(place);
        let through = matches!(ty, Ty::Ref { .. }) && !lends_view(ty);
        match kept_in(self.body, place).filter(|l| !through && !self.is_the_callers(*l)) {
            Some(l) => {
                self.body.local(l).mutable
                    && (self.assigned(runs, |b, target| kept_in(b, target) == Some(l))
                        || self.lent_anywhere(l))
            }
            None => {
                let range = matches!(ty.peeled_refs(), Ty::Range(_));
                self.assigned(runs, |b, target| range || !is_scalar(b.ty(target)))
                    || self.runs_code(runs)
            }
        }
    }

    /// Whether evaluating `args` may write where the receiver `recv` is kept: a view, a pointer or a
    /// trait object, read by the call itself, which is after them. `through` says that what it reads
    /// is behind the reference `recv` is, `s.find('a')` of an `s: &mut &str`.
    pub(super) fn receiver_written(&self, recv: ExprId, through: bool, args: &[ExprId]) -> bool {
        if args.is_empty() || !names_place(self.body, recv) {
            return false;
        }
        let assigned = |f: &dyn Fn(&Body, ExprId) -> bool| {
            args.iter().any(|a| self.assigned(&Runs::expr(self.body, *a), f))
        };
        let written = || args.iter().any(|a| self.has_writer_of(*a, true, Some(recv)));
        match kept_in(self.body, recv).filter(|l| !through && !self.is_the_callers(*l)) {
            Some(l) => {
                self.body.local(l).mutable
                    && (assigned(&|b, target| kept_in(b, target) == Some(l))
                        || self.lent_anywhere(l) && written())
            }
            // `self` is never another object.
            None if !through && matches!(self.body.expr(recv).kind, ExprKind::Local(_)) => {
                !matches!(self.ty(recv), Ty::Ref { .. } | Ty::Named { .. })
                    && (assigned(&|_, _| true) || written())
            }
            None => assigned(&|b, target| !is_scalar(b.ty(target))) || written(),
        }
    }

    /// Whether `runs` may give another value to a pointer or a reference the place `array` is
    /// found through, `p.cells` where `p` is one: the loop then goes on over the array that was
    /// there. A local's own array is always where it is.
    pub(super) fn found_elsewhere(&self, array: ExprId, runs: &Runs) -> bool {
        let base = match self.body.expr(array).kind {
            ExprKind::Block(b) => {
                return self.tail(b).is_none_or(|e| self.found_elsewhere(e, runs))
            }
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Index { base, .. }
            | ExprKind::Deref(base) => base,
            _ => return false,
        };
        match self.ty(base) {
            // A local that is a reference is never given another.
            Ty::Ref { .. } if matches!(self.body.expr(base).kind, ExprKind::Local(_)) => false,
            Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Slice { .. } => {
                self.given_another(base, runs)
            }
            _ => self.found_elsewhere(base, runs),
        }
    }

    /// The value of the block `b`.
    fn tail(&self, b: BlockId) -> Option<ExprId> {
        match self.body.stmt(*self.body.block(b).stmts.last()?).kind {
            StmtKind::Expr(e) => Some(e),
            _ => None,
        }
    }

    /// Whether `l` is a place of the caller's: a method's `self`, or what a closure captured.
    fn is_the_callers(&self, l: LocalId) -> bool {
        self.self_ptr == Some(l)
            || self.body.local(l).name == "self"
            || self.body.params.iter().take(self.body.captures).any(|p| *p == l)
    }

    /// Whether `runs` assigns a place `f` picks.
    fn assigned(&self, runs: &Runs, f: impl Fn(&Body, ExprId) -> bool) -> bool {
        runs.stmts.iter().any(|s| match self.body.stmt(*s).kind {
            StmtKind::Assign { target, .. } => f(self.body, target),
            _ => false,
        })
    }

    /// Whether the function gives a `&mut` of the local `l`, or of a part of it, to anything: a
    /// closure that writes it is given one, and may be called where `l` is not named.
    fn lent_anywhere(&self, l: LocalId) -> bool {
        let b = self.body;
        let of = |e: ExprId| kept_in(b, e) == Some(l);
        let writes = |x: LocalId| matches!(b.local(x).ty, Ty::Ref { mutable: true, .. });
        b.exprs.iter().any(|e| match &e.kind {
            ExprKind::Ref { mutable: true, place, .. } | ExprKind::DataPtr(place) => of(*place),
            ExprKind::Call { callee, args } => {
                self.writes_receiver(callee).is_some_and(of)
                    || args.iter().any(|a| matches!(b.ty(*a), Ty::Array { .. }) && of(*a))
            }
            ExprKind::Builtin { args, .. } => args.iter().any(|a| of(*a)),
            ExprKind::IfLet { binding, operand, .. } => writes(*binding) && of(*operand),
            ExprKind::Switch { subject, arms, .. } => {
                of(*subject) && arms.iter().any(|a| a.binding.is_some_and(writes))
            }
            _ => false,
        }) || b.stmts.iter().any(|s| match &s.kind {
            // `for &x in xs` of an array lends its elements; a slice's are elsewhere.
            StmtKind::For { bindings, subject, .. } => {
                matches!(b.ty(*subject), Ty::Array { .. })
                    && of(*subject)
                    && bindings.iter().flatten().any(|x| writes(*x))
            }
            _ => false,
        })
    }

    /// Whether `runs` runs code that is not written in it: a call, or the `drop` of a value it
    /// makes.
    fn runs_code(&self, runs: &Runs) -> bool {
        runs.exprs.iter().any(|e| {
            matches!(
                self.body.expr(*e).kind,
                ExprKind::Call { .. }
                    | ExprKind::Builtin { .. }
                    | ExprKind::Guarded { .. }
                    | ExprKind::Defaults
            ) || !names_place(self.body, *e) && !self.g.drop_is_std_only(self.ty(*e))
        })
    }
}

/// The local whose own storage `place` is, or is a part of: no reference, pointer or slice is
/// followed on the way, though what is kept there may be one.
pub(super) fn kept_in(body: &Body, mut place: ExprId) -> Option<LocalId> {
    loop {
        match body.expr(place).kind {
            ExprKind::Local(l) => return Some(l),
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Index { base, .. } => {
                let through = matches!(
                    body.ty(base),
                    Ty::Ref { .. }
                        | Ty::Ptr { .. }
                        | Ty::OwnPtr { .. }
                        | Ty::Slice { .. }
                        | Ty::ConstSlice(_)
                );
                if through {
                    return None;
                }
                place = base;
            }
            _ => return None,
        }
    }
}

/// A number, a `bool` or a `char`: writing one writes no pointer.
fn is_scalar(t: &Ty) -> bool {
    matches!(t.peeled_refs(), Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char)
}
