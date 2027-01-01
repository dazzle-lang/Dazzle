//! `#for f in T::fields`, written out once per field (spec §13.6).
//!
//! The checker leaves the loop in the tree as a [`StmtKind::While`] whose condition is an
//! [`ExprKind::Fields`], so every pass over a generic body reads it as what it is, a loop
//! that may run any number of times. A body copied for an instance knows the type, and there
//! the loop becomes one copy of its block per field: an `x[f]` reads that field, `f.name()`
//! is its name, and `f::Type` is its type.
//!
//! The copies have node ids of their own, and [`Copies`] says which node each was made from,
//! since what was decided about the body, where each value is built say, was decided about
//! those.

use std::collections::HashMap;

use crate::ty::{Param, Ty};
use crate::*;

/// Where the nodes [`unroll`] added to a body came from: the node of the body as it was
/// checked, however many loops it was copied out of.
#[derive(Clone, Debug, Default)]
pub struct Copies {
    /// Each with the copy of a loop's block it is in, a place in `around`.
    exprs: HashMap<ExprId, (ExprId, usize)>,
    blocks: HashMap<BlockId, (BlockId, usize)>,
    locals: HashMap<LocalId, LocalId>,
    /// For each copy of a loop's block, the copy that loop was itself in.
    around: Vec<Option<usize>>,
    /// For a closure copied out of a loop, whose body has another place among its parent's
    /// closures: the one it was checked as.
    owner: Option<BodyOwner>,
}

impl Copies {
    pub fn is_empty(&self) -> bool {
        self.exprs.is_empty() && self.blocks.is_empty() && self.owner.is_none()
    }

    /// The node `e` is a copy of, or `e`.
    pub fn expr(&self, e: ExprId) -> ExprId {
        self.exprs.get(&e).map_or(e, |(old, _)| *old)
    }

    /// The local `l` is a copy of, or `l`.
    pub fn local(&self, l: LocalId) -> LocalId {
        self.locals.get(&l).copied().unwrap_or(l)
    }

    /// Every copy of the expression `e`.
    pub fn of_expr(&self, e: ExprId) -> Vec<ExprId> {
        let of = self.exprs.iter().filter(|(_, (old, _))| *old == e);
        let mut out: Vec<ExprId> = of.map(|(new, _)| *new).collect();
        out.sort();
        out
    }

    /// Every copy of the local `l`.
    pub fn of_local(&self, l: LocalId) -> Vec<LocalId> {
        let of = self.locals.iter().filter(|(_, old)| **old == l);
        let mut out: Vec<LocalId> = of.map(|(new, _)| *new).collect();
        out.sort();
        out
    }

    /// What the copy `at` reads as `e`, which the body it was checked in said beside it: the
    /// copy made with it, or with a loop around it, or `e` itself where no loop held it.
    pub fn expr_beside(&self, at: ExprId, e: ExprId) -> ExprId {
        self.beside(at, e, &self.exprs)
    }

    /// [`Self::expr_beside`] of a block.
    pub fn block_beside(&self, at: ExprId, b: BlockId) -> BlockId {
        self.beside(at, b, &self.blocks)
    }

    fn beside<T: Copy + Eq>(&self, at: ExprId, of: T, copied: &HashMap<T, (T, usize)>) -> T {
        let mut pass = self.exprs.get(&at).map(|(_, p)| *p);
        while let Some(p) = pass {
            if let Some((new, _)) = copied.iter().find(|(_, (old, q))| *old == of && *q == p) {
                return *new;
            }
            pass = self.around[p];
        }
        of
    }
}

impl Body {
    /// Whose body this was checked as: `owner`, but for a closure copied out of a `#for`.
    pub fn checked_as(&self) -> &BodyOwner {
        self.copies.owner.as_ref().unwrap_or(&self.owner)
    }

    /// The last `#for` of the body itself, not of a closure in it: one inside another is
    /// built first, so this is one no other holds.
    pub fn field_loop(&self) -> Option<FieldLoop> {
        self.stmts.iter().enumerate().rev().find_map(|(i, s)| {
            let StmtKind::While { cond, body, .. } = s.kind else { return None };
            let ExprKind::Fields { over, field, bounds, .. } = &self.expr(cond).kind else {
                return None;
            };
            Some(FieldLoop {
                stmt: StmtId(i as u32),
                span: self.expr(cond).span,
                body,
                over: over.clone(),
                field: field.clone(),
                bounds: bounds.clone(),
            })
        })
    }

    /// Whether `e` is `x[f]`, the field a `#for` is at.
    pub fn field_read(&self, e: ExprId) -> bool {
        let ExprKind::Index { index, .. } = self.expr(e).kind else { return false };
        matches!(self.expr(index).kind, ExprKind::FieldIndex(_))
    }

    /// Whether the body, or a closure in it, has a `#for`.
    pub fn has_field_loop(&self) -> bool {
        self.exprs.iter().any(|e| matches!(e.kind, ExprKind::Fields { .. }))
            || self.closures.iter().any(Body::has_field_loop)
    }
}

/// One `#for` of a body.
#[derive(Clone, Debug)]
pub struct FieldLoop {
    pub stmt: StmtId,
    /// `T::fields`, as written.
    pub span: Span,
    pub body: BlockId,
    pub over: Ty,
    pub field: Param,
    pub bounds: Vec<ty::TraitRef>,
}

/// One field a `#for` goes over.
#[derive(Clone, Debug)]
pub struct LoopField {
    /// Its place among the struct's fields.
    pub index: usize,
    pub name: String,
    pub ty: Ty,
}

/// The loop `l` of `b` made into one block per field of `fields`, in their order. `types` is
/// what a type goes through once the field's own is in it: `f::Type::Item` has an answer only
/// then.
pub fn unroll(b: &mut Body, l: &FieldLoop, fields: &[LoopField], types: &dyn Fn(&Ty) -> Ty) {
    let span = b.stmt(l.stmt).span;
    let mut stmts = Vec::with_capacity(fields.len());
    for field in fields {
        let one = One { id: l.field.id, field, types };
        let mut c = Copier {
            b,
            one: &one,
            exprs: HashMap::new(),
            blocks: HashMap::new(),
            locals: HashMap::new(),
            labels: HashMap::new(),
        };
        let block = c.block(l.body);
        c.finish(l);
        stmts.push(block_stmt(b, span, block));
    }
    let all = push_block(b, Block { span, stmts });
    let e = push_expr(b, Expr { span, ty: Ty::Void, kind: ExprKind::Block(all) });
    forget(b, l.body);
    b.stmts[l.stmt.index()].kind = StmtKind::Expr(e);
}

fn block_stmt(b: &mut Body, span: Span, block: BlockId) -> StmtId {
    let e = push_expr(b, Expr { span, ty: Ty::Void, kind: ExprKind::Block(block) });
    push_stmt(b, Stmt { span, kind: StmtKind::Expr(e) })
}

fn push_stmt(b: &mut Body, s: Stmt) -> StmtId {
    let id = StmtId(b.stmts.len() as u32);
    b.stmts.push(s);
    id
}

fn push_block(b: &mut Body, block: Block) -> BlockId {
    let id = BlockId(b.blocks.len() as u32);
    b.blocks.push(block);
    id
}

/// What the loop's block held, left in the arenas with nothing pointing at it, says nothing
/// from here on: a pass that walks an arena rather than the tree would read types that are no
/// type of the instance.
fn forget(b: &mut Body, block: BlockId) {
    let mut left = walk::block_exprs(b, block);
    left.sort();
    for e in left {
        if let ExprKind::Closure { index, .. } = b.expr(e).kind {
            let c = &mut b.closures[index];
            for e in &mut c.exprs {
                (e.ty, e.kind) = (Ty::Void, ExprKind::Error);
            }
            for l in &mut c.locals {
                l.ty = Ty::Void;
            }
            for s in &mut c.stmts {
                s.kind = StmtKind::Error;
            }
            c.closures.clear();
        }
        let e = &mut b.exprs[e.index()];
        (e.ty, e.kind) = (Ty::Void, ExprKind::Error);
    }
    let mut blocks = vec![block];
    while let Some(x) = blocks.pop() {
        for s in std::mem::take(&mut b.blocks[x.index()].stmts) {
            let old = std::mem::replace(&mut b.stmts[s.index()].kind, StmtKind::Error);
            match old {
                StmtKind::Let { local: Some(l), .. } => b.locals[l.index()].ty = Ty::Void,
                StmtKind::LetTuple { locals, .. } | StmtKind::Parallel { results: locals, .. } => {
                    for l in locals.into_iter().flatten() {
                        b.locals[l.index()].ty = Ty::Void;
                    }
                }
                StmtKind::For { bindings, body, .. } => {
                    for l in bindings.into_iter().flatten() {
                        b.locals[l.index()].ty = Ty::Void;
                    }
                    blocks.push(body);
                }
                StmtKind::While { body, .. } => blocks.push(body),
                _ => {}
            }
        }
    }
}

/// One field, as the nodes of its copy are read.
struct One<'a> {
    id: u32,
    field: &'a LoopField,
    types: &'a dyn Fn(&Ty) -> Ty,
}

impl One<'_> {
    fn ty(&self, t: &Ty) -> Ty {
        let map = HashMap::from([(self.id, self.field.ty.clone())]);
        (self.types)(&ty::substitute(t, &map))
    }

    /// `x[f]`, given the kind of its index.
    fn is_index(&self, index: &ExprKind) -> bool {
        matches!(index, ExprKind::FieldIndex(id) if *id == self.id)
    }

    /// The node with the field's type in its types, and `f.name()` its name.
    fn node(&self, e: &mut Expr) {
        map_node_types(e, &|t| self.ty(t));
        if matches!(e.kind, ExprKind::FieldName(id) if id == self.id) {
            e.kind = ExprKind::Str(self.field.name.clone());
        }
    }

    /// A closure of the loop's block, whose nodes keep their ids: the body is a copy itself.
    fn closure(&self, c: &mut Body) {
        c.ret = self.ty(&c.ret);
        for l in &mut c.locals {
            l.ty = self.ty(&l.ty);
        }
        for i in 0..c.exprs.len() {
            if let ExprKind::Index { base, index } = c.exprs[i].kind {
                if self.is_index(&c.expr(index).kind) {
                    c.exprs[i].kind = ExprKind::Field { base, index: self.field.index };
                }
            }
            self.node(&mut c.exprs[i]);
        }
        for inner in &mut c.closures {
            self.closure(inner);
        }
    }
}

/// The copy of one loop's block for one field.
struct Copier<'a> {
    b: &'a mut Body,
    one: &'a One<'a>,
    /// Each node copied, by the one it is a copy of.
    exprs: HashMap<ExprId, ExprId>,
    blocks: HashMap<BlockId, BlockId>,
    locals: HashMap<LocalId, LocalId>,
    /// The labels of the loops in the block: C reaches a labelled loop with a `goto`, whose
    /// target is one place.
    labels: HashMap<u32, u32>,
}

impl Copier<'_> {
    fn block(&mut self, id: BlockId) -> BlockId {
        let Block { span, stmts } = self.b.block(id).clone();
        let stmts = stmts.into_iter().map(|s| self.stmt(s)).collect();
        let new = push_block(self.b, Block { span, stmts });
        self.blocks.insert(id, new);
        new
    }

    fn stmt(&mut self, id: StmtId) -> StmtId {
        let Stmt { span, kind } = self.b.stmt(id).clone();
        let kind = match kind {
            StmtKind::Let { local, init } => {
                let init = init.map(|e| self.expr(e));
                StmtKind::Let { local: local.map(|l| self.local(l)), init }
            }
            StmtKind::LetTuple { locals, init } => {
                let init = self.expr(init);
                StmtKind::LetTuple { locals: self.locals(locals), init }
            }
            StmtKind::Assign { target, op, value, bind } => {
                let target = self.expr(target);
                StmtKind::Assign { target, op, value: self.expr(value), bind }
            }
            StmtKind::Expr(e) => StmtKind::Expr(self.expr(e)),
            StmtKind::While { cond, body, label, forever } => {
                let cond = self.expr(cond);
                let label = self.label(label);
                StmtKind::While { cond, body: self.block(body), label, forever }
            }
            StmtKind::For { bindings, subject, body, shape, label, parallel, at_most, one_of } => {
                let one_of = one_of.map(|(p, of)| (self.expr(p), self.expr(of)));
                let at_most = self.locals(vec![at_most])[0];
                let subject = self.expr(subject);
                let bindings = self.locals(bindings);
                let label = self.label(label);
                let body = self.block(body);
                StmtKind::For { bindings, subject, body, shape, label, parallel, at_most, one_of }
            }
            StmtKind::Defer(s) => StmtKind::Defer(self.stmt(s)),
            StmtKind::Parallel { calls, results, at_most } => {
                let at_most = self.locals(vec![at_most])[0];
                let calls = calls.into_iter().map(|c| self.expr(c)).collect();
                StmtKind::Parallel { calls, results: self.locals(results), at_most }
            }
            StmtKind::Item(s) => StmtKind::Item(s),
            StmtKind::Error => StmtKind::Error,
        };
        push_stmt(self.b, Stmt { span, kind })
    }

    /// A local declared in the block, copied: every use of it comes after.
    fn local(&mut self, l: LocalId) -> LocalId {
        let mut copy = self.b.local(l).clone();
        copy.ty = self.one.ty(&copy.ty);
        let new = LocalId(self.b.locals.len() as u32);
        self.b.locals.push(copy);
        self.locals.insert(l, new);
        new
    }

    fn locals(&mut self, ls: Vec<Option<LocalId>>) -> Vec<Option<LocalId>> {
        ls.into_iter().map(|l| l.map(|l| self.local(l))).collect()
    }

    fn label(&mut self, label: Option<LoopLabel>) -> Option<LoopLabel> {
        let mut label = label?;
        let used = self.b.stmts.iter().filter_map(|s| match &s.kind {
            StmtKind::While { label: Some(l), .. } | StmtKind::For { label: Some(l), .. } => {
                Some(l.id)
            }
            _ => None,
        });
        // A loop is pushed after what it holds, so what this copy has named already counts.
        let new = used.chain(self.labels.values().copied()).max().map_or(0, |m| m + 1);
        self.labels.insert(label.id, new);
        label.id = new;
        Some(label)
    }

    fn expr(&mut self, id: ExprId) -> ExprId {
        let mut node = self.b.expr(id).clone();
        let kind = std::mem::replace(&mut node.kind, ExprKind::Error);
        node.kind = match kind {
            ExprKind::Local(l) => ExprKind::Local(self.locals.get(&l).copied().unwrap_or(l)),
            ExprKind::Index { base, index } if self.one.is_index(&self.b.expr(index).kind) => {
                ExprKind::Field { base: self.expr(base), index: self.one.field.index }
            }
            ExprKind::Closure { index, env } => {
                let env = env.into_iter().map(|e| self.expr(e)).collect();
                ExprKind::Closure { index: self.closure(index), env }
            }
            ExprKind::Break(Some(l)) => ExprKind::Break(Some(self.jump(l))),
            ExprKind::Continue(Some(l)) => ExprKind::Continue(Some(self.jump(l))),
            ExprKind::Block(b) => ExprKind::Block(self.block(b)),
            ExprKind::If { cond, then, else_branch } => {
                let cond = self.expr(cond);
                let then = self.block(then);
                ExprKind::If { cond, then, else_branch: else_branch.map(|b| self.block(b)) }
            }
            ExprKind::IfLet { binding, operand, then, else_branch } => {
                let operand = self.expr(operand);
                let binding = self.local(binding);
                let then = self.block(then);
                let else_branch = else_branch.map(|b| self.block(b));
                ExprKind::IfLet { binding, operand, then, else_branch }
            }
            ExprKind::Switch { subject, arms, default } => {
                let subject = self.expr(subject);
                let arms = arms
                    .into_iter()
                    .map(|a| Arm {
                        span: a.span,
                        variants: a.variants,
                        values: a.values.into_iter().map(|v| self.expr(v)).collect(),
                        binding: a.binding.map(|l| self.local(l)),
                        body: self.block(a.body),
                    })
                    .collect();
                ExprKind::Switch { subject, arms, default: default.map(|b| self.block(b)) }
            }
            ExprKind::Guarded { guard, init, value } => {
                let init = self.expr(init);
                let guard = self.local(guard);
                ExprKind::Guarded { guard, init, value: self.expr(value) }
            }
            ExprKind::Formatted { args, params, body } => {
                let args = args.into_iter().map(|a| self.expr(a)).collect();
                let params = params.into_iter().map(|l| self.local(l)).collect();
                ExprKind::Formatted { args, params, body: self.block(body) }
            }
            ExprKind::SpreadRest { of, from, to } => {
                ExprKind::SpreadRest { of: self.exprs.get(&of).copied().unwrap_or(of), from, to }
            }
            ExprKind::Expand { over, elem, pack, types, pattern } => {
                let over = over.into_iter().map(|e| self.expr(e)).collect();
                let elem = elem.into_iter().map(|l| self.local(l)).collect();
                ExprKind::Expand { over, elem, pack, types, pattern: self.expr(pattern) }
            }
            ExprKind::Or { operand, clause: OrClause::Block { binding, body } } => {
                let operand = self.expr(operand);
                let binding = binding.map(|l| self.local(l));
                let clause = OrClause::Block { binding, body: self.block(body) };
                ExprKind::Or { operand, clause }
            }
            ExprKind::Or { operand, clause: OrClause::Ignore } => {
                ExprKind::Or { operand: self.expr(operand), clause: OrClause::Ignore }
            }
            // Every kind that holds a block is above.
            other => remap_children(&other, &mut |e| self.expr(e)).unwrap_or(ExprKind::Error),
        };
        self.one.node(&mut node);
        let new = push_expr(self.b, node);
        self.exprs.insert(id, new);
        new
    }

    fn jump(&self, l: u32) -> u32 {
        self.labels.get(&l).copied().unwrap_or(l)
    }

    /// The closure `index` of the body, copied as one more of them.
    fn closure(&mut self, index: usize) -> usize {
        let new = self.b.closures.len();
        let mut c = self.b.closures[index].clone();
        self.one.closure(&mut c);
        let owner = BodyOwner::Closure { parent: Box::new(self.b.owner.clone()), index: new };
        moved(&mut c, owner);
        self.b.closures.push(c);
        new
    }

    /// What the body says of its nodes beside the tree, said of the copies too.
    fn finish(self, l: &FieldLoop) {
        let Copier { b, exprs, blocks, locals, .. } = self;
        let unsafe_blocks: Vec<BlockId> =
            b.unsafe_blocks.iter().filter_map(|x| blocks.get(x).copied()).collect();
        b.unsafe_blocks.extend(unsafe_blocks);
        let clones: Vec<ExprId> = b.clones.iter().filter_map(|e| exprs.get(e).copied()).collect();
        b.clones.extend(clones);
        let keys: Vec<_> =
            b.method_keys.iter().filter_map(|(e, k)| Some((*exprs.get(e)?, k.clone()))).collect();
        b.method_keys.extend(keys);
        let orders: Vec<_> =
            b.arg_orders.iter().filter_map(|(e, o)| Some((*exprs.get(e)?, o.clone()))).collect();
        b.arg_orders.extend(orders);
        let around = match b.stmt(l.stmt).kind {
            StmtKind::While { cond, .. } => b.copies.exprs.get(&cond).map(|(_, p)| *p),
            _ => None,
        };
        let pass = b.copies.around.len();
        b.copies.around.push(around);
        for (old, new) in exprs {
            let from = b.copies.expr(old);
            b.copies.exprs.insert(new, (from, pass));
        }
        for (old, new) in blocks {
            let from = b.copies.blocks.get(&old).map_or(old, |(from, _)| *from);
            b.copies.blocks.insert(new, (from, pass));
        }
        for (old, new) in locals {
            let from = b.copies.local(old);
            b.copies.locals.insert(new, from);
        }
    }
}

/// `c` owned as `owner`, and the closures in it by it, each remembering whose it was.
fn moved(c: &mut Body, owner: BodyOwner) {
    let was = std::mem::replace(&mut c.owner, owner.clone());
    c.copies.owner.get_or_insert(was);
    for (index, inner) in c.closures.iter_mut().enumerate() {
        moved(inner, BodyOwner::Closure { parent: Box::new(owner.clone()), index });
    }
}
