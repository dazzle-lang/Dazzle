//! Values move by default (spec §6.4, D-0106).
//!
//! A by-value read of a place the function owns — a local, a by-value parameter, a field
//! of either — whose type is not plain data moves it, with nothing written. This pass
//! writes the `Move` the source no longer spells, around each such read, before any other
//! phase sees the tree: flow then finds every move where it always found one, placement
//! places by them (the condition T-0117 set, that codegen never turns a read into a move),
//! and codegen lowers each as it lowers a written one.
//!
//! Which reads are by value is the classification flow analysis makes (`value` against
//! `place_only` in `dz_flow`): the operand of `let`, an argument, a field of a literal, a
//! returned value; not a method's receiver, the operand of `&`, the base of a `.` or an
//! index, or anything a comparison or a formatting macro refers to. The two must agree,
//! and flow reports a by-value read of a non-plain owned place left unmoved, so a context
//! one of them forgets is a diagnostic rather than a silent copy.
//!
//! Left as they are:
//!
//! - **plain data**, which copies: a copy and a move of it are the same bytes;
//! - **a read written `a.clone()`**, which is the copy asked for ([`hir::Body::clones`]);
//! - **a whole value nothing holds**, `make()`: it is the reader's already. A part of one,
//!   `make().name`, is moved out of it, as a part of a local is (T-0785);
//! - **a place the function does not own** — through a reference, a pointer, an index or
//!   a `static` — which flow refuses to move out of (`DZ0402`);
//! - **`return x` of a whole local**, which C++ already moves, and which a written move
//!   would keep from being built in place: nothing runs after it to see the difference.

use dz_hir::ty::Ty;
use dz_hir::{self as hir, BlockId, ExprId, StmtId};

use crate::TypeTable;

/// Write a `Move` around every by-value read of an owned place whose type is not plain.
pub(crate) fn insert(body: &mut hir::Body, table: &TypeTable) {
    part_from_clones(body, table);
    let mut w = Walk { body, table, wrap: Vec::new() };
    for root in w.body.roots() {
        match root {
            hir::BodyRoot::Root(b) => w.block(b),
            // Its value becomes the inherited fields, and a default's is the argument.
            hir::BodyRoot::BaseInit(e) | hir::BodyRoot::ParamDefault(_, e) => w.value(e),
            // A body of its own, whose moves were written as it was made.
            hir::BodyRoot::Closure(_) | hir::BodyRoot::Lifted(_) => {}
        }
    }
    // Wrapped last, so the walk above reads the tree as it was built.
    for e in std::mem::take(&mut w.wrap) {
        let node = w.body.exprs[e.index()].clone();
        let inner = ExprId(w.body.exprs.len() as u32);
        w.body.exprs.push(node);
        w.body.exprs[e.index()].kind = hir::ExprKind::Move(inner);
    }
}

/// Give each clone a part is read of, `a.clone().d`, a block of its own around it.
///
/// A clone is the place itself, listed in [`hir::Body::clones`], so what climbs from a part to
/// what it is a part of would come to `a`, and take the part out of that: `a` was then moved
/// from, its own `d` never dropped (T-1576). A block's value is one that nothing holds.
fn part_from_clones(body: &mut hir::Body, table: &TypeTable) {
    let mut of_clones: Vec<ExprId> = Vec::new();
    for node in &body.exprs {
        if let hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } =
            node.kind
        {
            if body.is_clone(base) && !table.plain(body.ty(base)) && !of_clones.contains(&base) {
                of_clones.push(base);
            }
        }
    }
    for e in of_clones {
        let node = body.exprs[e.index()].clone();
        let span = node.span;
        let copy = ExprId(body.exprs.len() as u32);
        body.exprs.push(node);
        body.clones.iter_mut().filter(|c| **c == e).for_each(|c| *c = copy);
        let stmt = StmtId(body.stmts.len() as u32);
        body.stmts.push(hir::Stmt { span, kind: hir::StmtKind::Expr(copy) });
        let block = BlockId(body.blocks.len() as u32);
        body.blocks.push(hir::Block { span, stmts: vec![stmt] });
        body.exprs[e.index()].kind = hir::ExprKind::Block(block);
    }
}

struct Walk<'a> {
    body: &'a mut hir::Body,
    table: &'a TypeTable,
    /// The reads to wrap, in the order found.
    wrap: Vec<ExprId>,
}

impl Walk<'_> {
    fn block(&mut self, id: BlockId) {
        for s in self.body.block(id).stmts.clone() {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, id: StmtId) {
        match self.body.stmt(id).kind.clone() {
            hir::StmtKind::Let { init, .. } => {
                if let Some(init) = init {
                    self.value(init);
                }
            }
            hir::StmtKind::LetTuple { init, .. } => self.value(init),
            hir::StmtKind::Assign { target, value, .. } => {
                self.value(value);
                self.read(target);
            }
            hir::StmtKind::Expr(e) => self.value(e),
            hir::StmtKind::While { cond, body, .. } => {
                self.read(cond);
                self.block(body);
            }
            hir::StmtKind::For { subject, body, shape, .. } => {
                // A user iterator is moved into the loop's own; an array or a slice is
                // walked in place, and a container through the iterator it hands out
                // (spec §10.4).
                if shape == hir::ForShape::Consuming
                    || matches!(
                        self.body.ty(subject).peeled(),
                        Ty::Named { .. } | Ty::Param(_) | Ty::Assoc(_)
                    )
                {
                    self.value(subject);
                } else {
                    self.read(subject);
                }
                self.block(body);
            }
            hir::StmtKind::Defer(inner) => self.stmt(inner),
            hir::StmtKind::Parallel { calls, .. } => {
                for c in calls {
                    self.value(c);
                }
            }
            hir::StmtKind::Item(_) | hir::StmtKind::Error => {}
        }
    }

    /// An expression whose value is taken: walked, then moved if it is an owned place that
    /// is not plain.
    fn value(&mut self, e: ExprId) {
        self.read(e);
        if self.moves(e) {
            self.wrap.push(e);
        } else if self.copies_a_base(e) {
            self.body.clones.push(e);
        }
    }

    /// Whether `e` is a struct with `virtual` methods copied from where `self`, a pointer or
    /// an index says: a derived struct may be there, and a copy of its base part is a base,
    /// so it is made as `.clone()` makes one, not byte for byte (spec §7.3, T-0807).
    fn copies_a_base(&self, e: ExprId) -> bool {
        let node = self.body.expr(e);
        matches!(&node.ty, Ty::Named { sym, .. }
            if self.table.struct_sig(*sym).is_some_and(|s| s.polymorphic))
            && matches!(
                node.kind,
                hir::ExprKind::Local(_) | hir::ExprKind::Deref(_) | hir::ExprKind::Index { .. }
            )
            && !self.owned_place(e)
            && !self.body.is_clone(e)
    }

    /// Whether a by-value read of `e` is a move.
    fn moves(&self, e: ExprId) -> bool {
        let node = self.body.expr(e);
        // A reference is never reset by a move: what it refers to is not the reader's.
        if matches!(node.ty, Ty::Ref { .. } | Ty::Error) || self.body.is_clone(e) {
            return false;
        }
        !self.table.plain(&node.ty)
            && (self.owned_place(e) || self.body.part_of_temporary(e).is_some())
    }

    /// A local this function owns, or a field of one reached without a pointer: what a
    /// move may reset (spec §6.4). `self` is a receiver, not owned.
    fn owned_place(&self, e: ExprId) -> bool {
        match &self.body.expr(e).kind {
            hir::ExprKind::Local(l) => self.body.local(*l).name != "self",
            hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                !matches!(self.body.ty(*base), Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. })
                    && self.owned_place(*base)
            }
            _ => false,
        }
    }

    /// The parts of a place it is built from: `a.b[i].c` reads `i`, and refers to `a.b`.
    fn place_bases(&mut self, e: ExprId) {
        match self.body.expr(e).kind.clone() {
            hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                self.place_bases(base)
            }
            hir::ExprKind::Index { base, index } => {
                self.read(base);
                self.value(index);
            }
            hir::ExprKind::Deref(inner) => self.read(inner),
            hir::ExprKind::Local(_) => {}
            // The value a part is read of, `make(s).name`: what it is made from is taken as
            // it is anywhere else (T-0785).
            _ => self.read(e),
        }
    }

    /// Walk an expression without taking its value, finding the by-value reads inside it.
    fn read(&mut self, e: ExprId) {
        match self.body.expr(e).kind.clone() {
            hir::ExprKind::Local(_)
            | hir::ExprKind::Field { .. }
            | hir::ExprKind::TupleIndex { .. }
            | hir::ExprKind::Index { .. }
            | hir::ExprKind::Deref(_) => self.place_bases(e),
            hir::ExprKind::Ref { place, .. } => self.read(place),
            // A move written out already moves; what it moves is walked for its parts.
            hir::ExprKind::Move(inner) => self.read(inner),
            hir::ExprKind::Unary { operand, .. } | hir::ExprKind::Cast { operand, .. } => {
                self.value(operand)
            }
            hir::ExprKind::Binary { op, lhs, rhs } => match self.body.asked_if_none(op, lhs, rhs) {
                // A part of a value nothing holds is still taken out of it, `make().name`,
                // so that each is dropped once (T-0785).
                Some(asked) if self.body.part_of_temporary(asked).is_none() => self.read(asked),
                _ => {
                    self.value(lhs);
                    self.value(rhs);
                }
            },
            hir::ExprKind::Range { start, end, .. } => {
                for x in [start, end].into_iter().flatten() {
                    self.value(x);
                }
            }
            hir::ExprKind::StructLit { fields, .. } => {
                for f in fields.into_iter().flatten() {
                    self.value(f);
                }
            }
            hir::ExprKind::UnionVariant { payload, .. } => {
                for f in payload.into_iter().flatten() {
                    self.value(f);
                }
            }
            hir::ExprKind::Tuple(parts)
            | hir::ExprKind::ArrayLit(parts)
            | hir::ExprKind::Closure { env: parts, .. } => {
                for p in parts {
                    self.value(p);
                }
            }
            // A pack's tuple passed on as its elements: every one is taken (spec §8.7).
            hir::ExprKind::Spread { base: inner, .. } => self.value(inner),
            // A pattern over a pack takes its tuple only where it takes the element.
            hir::ExprKind::Expand { over, elem, pattern, .. } => {
                let before = self.wrap.len();
                self.value(pattern);
                // Each tuple walked, taken where the pattern takes its element. A pattern
                // over the pack's types alone has no tuple to take.
                for (o, el) in over.iter().zip(&elem) {
                    let takes = self.wrap[before..].iter().any(
                        |w| matches!(self.body.expr(*w).kind, hir::ExprKind::Local(l) if l == *el),
                    );
                    if takes {
                        self.value(*o);
                    } else {
                        self.read(*o);
                    }
                }
            }
            hir::ExprKind::Call { callee, args } => {
                match callee {
                    hir::Callee::Method { recv, .. } | hir::Callee::BaseMethod { recv, .. } => {
                        self.read(recv)
                    }
                    hir::Callee::Value(v) => self.value(v),
                    _ => {}
                }
                for a in args {
                    self.value(a);
                }
            }
            hir::ExprKind::Len(base) | hir::ExprKind::DataPtr(base) => self.read(base),
            // `construct(dst, …)`, `destroy(dst)` and `move_out(dst)` act on `dst` in place
            // (spec §14.3).
            hir::ExprKind::Builtin { name, args }
                if matches!(name.as_str(), "construct" | "destroy" | "move_out") =>
            {
                let mut rest = args.into_iter();
                if let Some(dst) = rest.next() {
                    self.read(dst);
                }
                for a in rest {
                    self.value(a);
                }
            }
            hir::ExprKind::Builtin { args, .. } | hir::ExprKind::Intrinsic { args, .. } => {
                for a in args {
                    self.value(a);
                }
            }
            hir::ExprKind::Block(b) => self.block(b),
            hir::ExprKind::If { cond, then, else_branch } => {
                self.value(cond);
                self.block(then);
                if let Some(b) = else_branch {
                    self.block(b);
                }
            }
            hir::ExprKind::Guarded { init, value, .. } => {
                self.value(init);
                self.value(value);
            }
            hir::ExprKind::Formatted { args, body, .. } => {
                for a in args {
                    self.value(a);
                }
                self.block(body);
            }
            // A reference binding refers into the operand; a plain one takes the value out,
            // as `or` does (18.61).
            hir::ExprKind::IfLet { binding, operand, then, else_branch } => {
                if matches!(self.body.local(binding).ty, Ty::Ref { .. }) {
                    self.read(operand);
                } else {
                    self.value(operand);
                }
                self.block(then);
                if let Some(b) = else_branch {
                    self.block(b);
                }
            }
            hir::ExprKind::Switch { subject, arms, default } => {
                self.read(subject);
                for a in arms {
                    self.block(a.body);
                }
                if let Some(b) = default {
                    self.block(b);
                }
            }
            hir::ExprKind::Or { operand, clause } => {
                self.value(operand);
                match clause {
                    hir::OrClause::Value(v) => self.value(v),
                    hir::OrClause::Block { body, .. } => self.block(body),
                    hir::OrClause::Ignore | hir::OrClause::Unreachable => {}
                }
            }
            hir::ExprKind::Return(Some(v)) => {
                if matches!(self.body.expr(v).kind, hir::ExprKind::Local(_))
                    && !self.copies_a_base(v)
                {
                    self.read(v);
                } else {
                    self.value(v);
                }
            }
            hir::ExprKind::SliceRange { base, start, end } => {
                self.read(base);
                for x in [start, end].into_iter().flatten() {
                    self.value(x);
                }
            }
            _ => {}
        }
    }
}
