//! Each kind of expression, as a value.

use dz_check::storage;
use dz_hir::ty::Ty;
use dz_hir::{BinaryOp, ExprId, ExprKind, UnaryOp};

use super::lower::{Dest, Lower, Place};
use super::types::{self, is_pointer};
use super::{Callee, Element, Ending, Given, Made, NameId, NameKind, Op, Origin, Path, Step, Why};

impl Lower<'_> {
    pub fn value(&mut self, e: ExprId) -> NameId {
        self.value_to(e, None)
    }

    /// The value of `e`, made in `want` where it can be: a value there already, a literal, is
    /// another name's.
    pub fn value_to(&mut self, e: ExprId, want: Option<NameId>) -> NameId {
        self.at(self.body.expr(e).span, Origin::Expr(e), |l| l.value_here(e, want))
    }

    fn value_here(&mut self, e: ExprId, want: Option<NameId>) -> NameId {
        let ty = self.ty(e);
        if self.body.is_clone(e) && !self.plain(ty) {
            return self.cloned(e, want);
        }
        self.uncopied(e, want)
    }

    /// `e.clone()`: a copy of what is at `e`, which the statement ends where nothing holds it.
    fn cloned(&mut self, e: ExprId, want: Option<NameId>) -> NameId {
        let ty = self.ty(e).clone();
        let p = match self.control_or_none(e) {
            Some(n) => Place::of(n),
            None => self.place_here(e),
        };
        let of = self.borrow(None, Ty::reference(false, ty.clone()), p.path, false);
        let to = self.want(want, &ty);
        self.call(Some(to), Callee::Clone, vec![of], Why::Clone);
        to
    }

    fn control_or_none(&mut self, e: ExprId) -> Option<NameId> {
        self.is_control(e).then(|| self.uncopied(e, None))
    }

    /// The value of `e` itself, where it is one a `.clone()` copies.
    pub fn uncopied(&mut self, e: ExprId, want: Option<NameId>) -> NameId {
        let body = self.body;
        let ty = self.ty(e);
        if self.roots.contains_key(&e) {
            return self.read_expr(e, want, false);
        }
        match &body.expr(e).kind {
            ExprKind::Error => {
                self.unknown("an expression the checker refused");
                self.literal(ty, None)
            }
            ExprKind::Int(v) => self.literal(ty, Some(*v)),
            ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::Null
            | ExprKind::NoneOpt
            | ExprKind::FnItem { .. }
            | ExprKind::MethodItem { .. }
            | ExprKind::EnumVariant { .. }
            | ExprKind::TypeQuery { .. }
            | ExprKind::Reflect { .. }
            | ExprKind::FieldIndex(_)
            | ExprKind::FieldName(_)
            | ExprKind::Fields { .. }
            // Where the program is, its text, and the placement its result goes to: none is
            // made by the program, and none ends in it.
            | ExprKind::Intrinsic { .. } => self.literal(ty, None),
            ExprKind::Local(_)
            | ExprKind::Static(_)
            | ExprKind::Const(_)
            | ExprKind::AssocConst { .. }
            | ExprKind::Field { .. }
            | ExprKind::TupleIndex { .. }
            | ExprKind::Index { .. }
            | ExprKind::Deref(_) => {
                // Read as a part of what nothing holds, it is moved out of it with no `move`
                // written (T-0785).
                let part = !self.plain(ty) && body.part_of_temporary(e).is_some();
                self.read_expr(e, want, part)
            }
            ExprKind::Move(inner) => self.moved(*inner, want),
            ExprKind::Ref { mutable, place, temporary } => {
                self.reference(e, *mutable, *place, *temporary, want)
            }
            ExprKind::SliceRange { base, start, end } => {
                self.hold_root(*base, true);
                let p = self.place(*base);
                let (p, t) = self.memory(p, self.ty(*base));
                // A pointer is to the first of its elements.
                let (p, _) = if is_pointer(&t) { self.through_one(p, &t) } else { (p, t) };
                for bound in [start, end].into_iter().flatten() {
                    let v = self.value(*bound);
                    self.used(v);
                }
                let mutable = matches!(ty, Ty::Slice { mutable: true, .. });
                // One from the first of them on counts them as what it is of does.
                let from_first = start.is_none_or(|s| {
                    matches!(self.known_index(s), Some(Element::Literal(0)))
                });
                let path = match from_first && p.memory {
                    true => p.path,
                    false => p.path.then(Step::Range),
                };
                self.borrow(want, ty.clone(), path, mutable)
            }
            ExprKind::DataPtr(inner) => {
                let p = self.place(*inner);
                let (p, _) = self.memory(p, self.ty(*inner));
                self.borrow(want, ty.clone(), p.path.then(Step::Range), true)
            }
            ExprKind::Len(inner) => {
                if matches!(self.ty(*inner).peeled_refs(), Ty::Array { .. }) {
                    // Known as the program is built; what makes the array runs all the same (r506).
                    self.place(*inner);
                    return self.literal(ty, None);
                }
                let view = self.view_value(*inner, None);
                let to = self.want(want, ty);
                self.make(to, Made::Len, &[view]);
                to
            }
            ExprKind::Unary { op, operand } => {
                let v = self.operand(*operand);
                if let (UnaryOp::Neg, NameKind::Literal(Some(n))) =
                    (op, &self.out.names[v.index()].kind)
                {
                    let n = n.checked_neg();
                    return self.literal(ty, n);
                }
                self.worked_out(ty, want, &[v])
            }
            ExprKind::Binary { op: BinaryOp::And, lhs, rhs } => {
                self.short_circuit(true, *lhs, *rhs, want)
            }
            ExprKind::Binary { op: BinaryOp::Or, lhs, rhs } => {
                self.short_circuit(false, *lhs, *rhs, want)
            }
            ExprKind::Binary { op, lhs, rhs } => {
                if let Some(asked) = body.asked_if_none(*op, *lhs, *rhs) {
                    let v = self.lent(asked);
                    return self.worked_out(ty, want, &[v]);
                }
                let a = self.operand(*lhs);
                let b = self.operand(*rhs);
                self.worked_out(ty, want, &[a, b])
            }
            // The object is of where the text is kept, or of a copy of the view that lives to the
            // end of the block (spec §7.6, r507).
            ExprKind::Cast { operand, .. } if self.is_object_of_a_view(ty, *operand) => {
                let copied = storage::object_of_a_copy(self.table, self.res, body, e);
                let p = match (copied, &body.expr(*operand).kind) {
                    (None, ExprKind::Ref { place, .. }) => match body.expr(*place).kind {
                        ExprKind::AssocConst { .. } => {
                            let of = self.ty(*place).clone();
                            Place::of(self.name(NameKind::Const(*place), of, self.at.0))
                        }
                        _ => self.place(*place),
                    },
                    _ => Place::of(self.copy_of_a_view(*operand)),
                };
                self.borrow(want, ty.clone(), p.path, false)
            }
            ExprKind::Cast { operand, .. } => {
                let v = self.value(*operand);
                if self.is_literal(v) {
                    return self.literal(ty, None);
                }
                let scalar = matches!(ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char);
                if scalar {
                    return self.worked_out(ty, want, &[v]);
                }
                let to = self.want(want, ty);
                self.make(to, Made::Convert, &[v]);
                to
            }
            ExprKind::Range { start, end, .. } => {
                let parts: Vec<NameId> =
                    [start, end].into_iter().flatten().map(|b| self.value(*b)).collect();
                let to = self.want(want, ty);
                self.make(to, Made::Range, &parts);
                to
            }
            ExprKind::StructLit { ty: sym, fields } => {
                self.struct_lit(e, *sym, fields, ty, want)
            }
            ExprKind::UnionVariant { owner, index, payload, whole } => {
                self.union_lit(e, (*owner, *index), payload, *whole, ty, want)
            }
            ExprKind::Tuple(parts) => self.tuple(e, parts, ty, want),
            ExprKind::ArrayLit(parts) => self.array(e, parts, ty, want),
            ExprKind::Spread { .. }
            | ExprKind::SpreadRest { .. }
            | ExprKind::Expand { .. }
            | ExprKind::Expanded(_) => self.pack_entry(e, want),
            ExprKind::Call { .. } if self.reads_through(e) => self.read_expr(e, want, false),
            ExprKind::Call { callee, args } => self.call_expr(e, callee, args, want).0,
            ExprKind::Closure { index, env } => {
                let parts: Vec<NameId> = env.iter().map(|c| self.captured(*c)).collect();
                let mut parts: Vec<_> =
                    parts.into_iter().map(|p| (None, Given::Value(p))).collect();
                if !env.is_empty() {
                    let span = self.body.expr(e).span;
                    let none = Ty::Tuple(Vec::new());
                    let kept = self.name(NameKind::Captures, none.clone(), span);
                    self.captures.push(kept);
                    let at = self.borrow(None, Ty::reference(false, none), Path::of(kept), false);
                    // It reads where they are, and never writes that.
                    parts.push((Some(Step::Part(1)), Given::Value(at)));
                }
                let to = self.want(want, ty);
                self.op(Op::Make { to, what: Made::Closure(*index), parts });
                to
            }
            ExprKind::Builtin { name, args } => self.builtin(e, name, args, ty, want),
            ExprKind::DefaultArg(index) => match self.calls.last() {
                Some(&call) => self.param_default_value(call, *index, ty, want),
                None => {
                    self.unknown("an argument left to its default outside a call");
                    self.literal(ty, None)
                }
            },
            ExprKind::Defaults => self.default_value(ty, want),
            ExprKind::Guarded { guard, init, value } => {
                let g = self.guard(*guard, *init);
                self.holds(g);
                self.value_to(*value, want)
            }
            ExprKind::Block(_)
            | ExprKind::If { .. }
            | ExprKind::IfLet { .. }
            | ExprKind::Switch { .. }
            | ExprKind::Formatted { .. }
            | ExprKind::Or { .. } => self.control_value(e, ty, want),
            ExprKind::Return(v) => {
                self.return_value(*v);
                self.nothing()
            }
            ExprKind::Break(label) => {
                self.jump(*label, true);
                self.nothing()
            }
            ExprKind::Continue(label) => {
                self.jump(*label, false);
                self.nothing()
            }
        }
    }

    /// What a closure keeps of `e`: where that is. Of one that is a view itself C keeps the view, or
    /// the place where it may change after this (§7.8), in an array that each pass of a loop
    /// writes over: a closure that outlives the name is not one of what it viewed.
    fn captured(&mut self, e: ExprId) -> NameId {
        let ExprKind::Ref { place, mutable, .. } = self.body.expr(e).kind else {
            return self.value(e);
        };
        if !types::lends_view(self.ty(e)) && !types::ref_to_ref(self.table, self.ty(e)) {
            return self.value(e);
        }
        let p = self.place(place);
        let r = Ty::reference(mutable, self.ty(place).clone());
        self.borrow(None, r, p.path, mutable)
    }

    /// What control flow gives, each way through it writing the one name.
    fn control_value(&mut self, e: ExprId, ty: &Ty, want: Option<NameId>) -> NameId {
        if matches!(ty, Ty::Void | Ty::Never) {
            self.flow(e, &Dest::None);
            return self.nothing();
        }
        let to = want.unwrap_or_else(|| self.bare(ty.clone()));
        let into = self.name_ty(to).clone();
        self.flow(e, &Dest::Into(to, into));
        if want.is_none() {
            // Older than nothing the branches made, which ended with them.
            self.ends_with_statement(to);
        }
        to
    }

    /// Whether `e` says which way to go, and each way gives its own value.
    pub fn is_control(&self, e: ExprId) -> bool {
        matches!(
            self.body.expr(e).kind,
            ExprKind::Block(_)
                | ExprKind::If { .. }
                | ExprKind::IfLet { .. }
                | ExprKind::Switch { .. }
                | ExprKind::Or { .. }
                | ExprKind::Formatted { .. }
        )
    }

    /// Lowers `e`, whose value goes to `dest`.
    pub fn value_into(&mut self, e: ExprId, dest: &Dest) {
        if self.is_control(e) && !self.body.is_clone(e) {
            self.at(self.body.expr(e).span, Origin::Expr(e), |l| l.flow(e, dest));
            return;
        }
        match dest {
            Dest::None => self.discard(e),
            Dest::Into(to, ty) => {
                let v = self.value_as(e, ty, Some(*to));
                if !matches!(self.ty(e), Ty::Void | Ty::Never) {
                    self.at(self.body.expr(e).span, Origin::Expr(e), |l| l.store(*to, v));
                }
            }
            Dest::Return => {
                self.at(self.body.expr(e).span, Origin::Expr(e), |l| l.return_value(Some(e)));
            }
        }
    }

    /// `e` as a statement: what it gives, nobody keeps, and it is dropped at once.
    pub fn discard(&mut self, e: ExprId) {
        if self.is_control(e) && !self.body.is_clone(e) {
            self.value_into(e, &Dest::None);
            return;
        }
        let v = self.value(e);
        if self.out.names[v.index()].owns {
            self.end_name(v, Ending::Drop);
        }
    }

    /// `v`, already made, goes to `dest`.
    pub fn put(&mut self, dest: &Dest, v: NameId, from: &Ty) {
        match dest {
            Dest::None => {
                if self.out.names[v.index()].owns {
                    self.end_name(v, Ending::Drop);
                }
            }
            Dest::Into(to, ty) => {
                let v = self.coerce(v, from, ty, Some(*to));
                self.store(*to, v);
            }
            Dest::Return => self.return_name(v, from),
        }
    }

    /// A plain value, worked out of `parts` and of what those refer to.
    pub fn worked_out(&mut self, ty: &Ty, want: Option<NameId>, parts: &[NameId]) -> NameId {
        if parts.iter().all(|p| self.is_literal(*p)) {
            return self.literal(ty, None);
        }
        let to = self.want(want, ty);
        let parts = parts.iter().map(|p| (None, Given::Value(*p))).collect();
        self.op(Op::Make { to, what: Made::Operator, parts });
        to
    }

    /// An operand only read: a value, or a reference to one that a copy of would be a move.
    fn operand(&mut self, e: ExprId) -> NameId {
        match self.plain(self.ty(e)) {
            true => self.value(e),
            false => self.lent(e),
        }
    }

    /// Whether `of`, made a `to`, is a `&` of a text or a slice made a trait object.
    fn is_object_of_a_view(&self, to: &Ty, of: ExprId) -> bool {
        matches!(self.ty(of), Ty::Ref { mutable: false, inner }
            if storage::may_be_text(self.table, inner))
            && storage::is_object(self.res, to)
    }

    /// `e` lent for as long as the statement.
    pub fn lent(&mut self, e: ExprId) -> NameId {
        let p = self.place(e);
        let ty = Ty::reference(false, self.ty(e).clone());
        match p.memory {
            true => self.view_value(e, None),
            false => self.borrow(None, ty, p.path, false),
        }
    }

    /// The value at the place `e` names.
    fn read_expr(&mut self, e: ExprId, want: Option<NameId>, moved: bool) -> NameId {
        let ty = self.ty(e);
        let p = self.place_here(e);
        self.read_place(p, ty, want, moved)
    }

    /// The value of type `ty` at `p`. Of a view's memory, that is the view.
    pub fn read_place(&mut self, p: Place, ty: &Ty, want: Option<NameId>, moved: bool) -> NameId {
        if p.path.steps.is_empty() && self.is_literal(p.path.root) {
            return p.path.root;
        }
        if p.memory {
            return self.borrow(want, ty.clone(), p.path, types::views_to_write(ty));
        }
        if self.is_made(&p) && self.out.names[p.path.root.index()].owns {
            // Nothing else has it: it is whoever asked's.
            return p.path.root;
        }
        let moved = moved && !self.plain(ty);
        self.read(want, ty, p.path, moved)
    }

    /// `move e`. A value nothing holds is its taker's already.
    pub fn moved(&mut self, e: ExprId, want: Option<NameId>) -> NameId {
        let ty = self.ty(e);
        if self.plain(ty) || !self.is_place(e) || self.body.is_clone(e) {
            return self.value_to(e, want);
        }
        self.at(self.body.expr(e).span, Origin::Expr(e), |l| l.read_expr(e, want, true))
    }
}
