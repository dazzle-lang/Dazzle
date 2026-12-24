//! Where a body drops values, and of which types (spec §6.5).
//!
//! A `drop` is code, and what it writes through a handle ends the views its caller holds as a
//! call's writes do (T-0795). No line of the program shows it running, so each place a value
//! dies is found here once, for [`crate::rc_writes`], which asks what a function's drops may
//! write, and for the ties walk, which ends views where they run.
//!
//! What cannot be told is taken to drop: a local moved out on some path only, a `for` over
//! values it consumes. A local moved out on every path is not (`List::push` drops nothing of
//! its element's), or every call that hands a value on would count its drop.

use std::collections::{HashMap, HashSet};

use dz_check::TypeTable;
use dz_hir::ty::Ty;
use dz_hir::StmtKind;
use dz_hir::{self as hir, BlockId, Body, BodyOwner, Callee, ExprId, ExprKind, LocalId, StmtId};

/// Where the values a body drops die.
/// Whether a `for` over a `ty` takes the value, an iterator, for its own: not one it is lent, nor
/// an array, whose elements it takes.
pub(crate) fn takes_iterator(ty: &Ty) -> bool {
    matches!(ty, Ty::Named { .. } | Ty::Param(_) | Ty::Assoc(_))
}

#[derive(Default)]
pub struct DropPoints {
    /// What is dropped once an expression has been evaluated: a value nothing keeps, a
    /// temporary of the statement it is the whole of, what `destroy` is given.
    pub after: HashMap<ExprId, Vec<Ty>>,
    /// What an assignment drops: the value it replaces.
    pub replaced: HashMap<StmtId, Ty>,
    /// The iterator a `for` took, by its statement: dropped as the loop ends (T-0992).
    pub walked: HashMap<StmtId, Ty>,
    /// The locals that own something and may still hold it where their scope ends.
    pub locals: HashSet<LocalId>,
}

impl DropPoints {
    pub fn of(body: &Body, table: &TypeTable) -> DropPoints {
        let mut out = DropPoints::default();
        let owns = |ty: &Ty| owns(table, ty);
        let mut parent: HashMap<ExprId, ExprId> = HashMap::new();
        // The blocks whose value something takes: the last statement's value is not dropped
        // there but by whoever takes the block's.
        let mut taken: HashSet<BlockId> = HashSet::new();
        for (i, e) in body.exprs.iter().enumerate() {
            let id = ExprId(i as u32);
            for c in crate::release::children(body, id) {
                parent.insert(c, id);
            }
            if owns(&e.ty) {
                taken.extend(blocks_of(&e.kind));
            }
        }
        if owns(&body.ret) {
            taken.insert(body.root);
        }
        for (i, b) in body.blocks.iter().enumerate() {
            let id = BlockId(i as u32);
            for (at, &s) in b.stmts.iter().enumerate() {
                match &body.stmt(s).kind {
                    StmtKind::Let { local: Some(l), .. } => {
                        if owns(&body.local(*l).ty) && !moved_after(body, &b.stmts[at + 1..], *l) {
                            out.locals.insert(*l);
                        }
                    }
                    StmtKind::Let { local: None, init: Some(e) } => out.dies(body, &owns, *e, *e),
                    StmtKind::LetTuple { locals, init } => {
                        for l in locals.iter().flatten() {
                            if owns(&body.local(*l).ty)
                                && !moved_after(body, &b.stmts[at + 1..], *l)
                            {
                                out.locals.insert(*l);
                            }
                        }
                        // A part no name takes is dropped at once.
                        if locals.iter().any(Option::is_none) {
                            out.dies(body, &owns, *init, *init);
                        }
                    }
                    StmtKind::Expr(e) => {
                        let value = at + 1 == b.stmts.len() && taken.contains(&id);
                        if !value {
                            out.dies(body, &owns, *e, *e);
                        }
                    }
                    StmtKind::Assign { target, op: hir::AssignOp::Assign, value, bind: false } => {
                        let to = body.ty(*target);
                        // A constructor's own statements build the fields they assign first.
                        let builds = matches!(body.owner, BodyOwner::Ctor { .. })
                            && id == body.root
                            && first_to(body, &b.stmts[..at], *target);
                        let through = matches!(to, Ty::Ref { .. })
                            && !matches!(body.ty(*value), Ty::Ref { .. });
                        let to = if through { to.peeled_refs() } else { to };
                        if owns(to) && !builds {
                            out.replaced.insert(s, to.clone());
                        }
                    }
                    StmtKind::For { bindings, subject, body: inner, .. } => {
                        let of = body.ty(*subject);
                        if takes_iterator(of) && owns(of) && !out.after.contains_key(subject) {
                            out.walked.insert(s, of.clone());
                        }
                        for l in bindings.iter().flatten() {
                            if owns(&body.local(*l).ty) && !moved_in_block(body, *inner, *l) {
                                out.locals.insert(*l);
                            }
                        }
                    }
                    StmtKind::Parallel { results, .. } => out
                        .locals
                        .extend(results.iter().flatten().filter(|l| owns(&body.local(**l).ty))),
                    _ => {}
                }
            }
        }
        for l in &body.params {
            // `self` is typed as the value and is always lent (spec §7.3); a constructor's is
            // what it returns.
            let lent = body.local(*l).name == "self";
            if !lent && owns(&body.local(*l).ty) && !moved_in_block(body, body.root, *l) {
                out.locals.insert(*l);
            }
        }
        // `&make()` written out lives to the end of its block (spec §6.5).
        out.locals.extend(body.held.iter().map(|(_, l)| *l).filter(|l| owns(&body.local(*l).ty)));
        // Each is found from the expression that views it, `&make().x` for `make()`.
        let viewers: HashSet<ExprId> = body.held.iter().map(|(e, _)| *e).collect();
        let held = |value: ExprId| {
            let mut at = value;
            loop {
                if viewers.contains(&at) {
                    return true;
                }
                let part = at == value
                    || matches!(
                        body.expr(at).kind,
                        ExprKind::Field { .. }
                            | ExprKind::TupleIndex { .. }
                            | ExprKind::Index { .. }
                    );
                match parent.get(&at) {
                    Some(&up) if part => at = up,
                    _ => return false,
                }
            }
        };
        for (i, e) in body.exprs.iter().enumerate() {
            let id = ExprId(i as u32);
            match &e.kind {
                ExprKind::IfLet { binding, then, .. } => {
                    if owns(&body.local(*binding).ty) && !moved_in_block(body, *then, *binding) {
                        out.locals.insert(*binding);
                    }
                }
                ExprKind::Or {
                    clause: hir::OrClause::Block { binding: Some(l), body: b }, ..
                } => {
                    if owns(&body.local(*l).ty) && !moved_in_block(body, *b, *l) {
                        out.locals.insert(*l);
                    }
                }
                // What `f() or ignore` made is dropped there.
                ExprKind::Or { operand, clause: hir::OrClause::Ignore } => {
                    out.dies(body, &owns, *operand, id);
                }
                ExprKind::Switch { arms, .. } => out.locals.extend(
                    arms.iter().filter_map(|a| a.binding).filter(|l| owns(&body.local(*l).ty)),
                ),
                ExprKind::Builtin { name, args } if name == "destroy" => {
                    if let Some(a) = args.first() {
                        out.dies(body, &owns, *a, id);
                    }
                }
                // What a closure captures by value dies with it.
                ExprKind::Closure { env, .. } => {
                    for c in env {
                        if owns(body.ty(*c)) {
                            out.dies(body, &owns, *c, id);
                        }
                    }
                }
                _ => {}
            }
            // A value made and only read, never bound or handed on: `make().name.len()`. It
            // dies with its statement.
            if !makes(body, table, id) || !owns(&e.ty) || held(id) {
                continue;
            }
            let Some(&p) = parent.get(&id) else { continue };
            let read = match &body.expr(p).kind {
                ExprKind::Ref { .. }
                | ExprKind::Field { .. }
                | ExprKind::TupleIndex { .. }
                | ExprKind::Index { .. }
                | ExprKind::SliceRange { .. }
                | ExprKind::Deref(_)
                | ExprKind::Unary { .. }
                | ExprKind::Binary { .. }
                | ExprKind::Cast { .. }
                | ExprKind::Len(_)
                | ExprKind::DataPtr(_)
                | ExprKind::Formatted { .. }
                | ExprKind::Switch { .. } => true,
                ExprKind::Call { callee, .. } => {
                    matches!(callee, Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } if *recv == id)
                }
                ExprKind::IfLet { binding, .. } => {
                    matches!(body.local(*binding).ty, Ty::Ref { .. })
                }
                _ => false,
            };
            if read {
                // The statement's own expression; and an `if`'s condition by itself, whose
                // temporaries may go before its branches run.
                let mut at = id;
                while let Some(&up) = parent.get(&at) {
                    if matches!(body.expr(up).kind, ExprKind::If { .. }) {
                        out.dies(body, &owns, id, at);
                    }
                    at = up;
                }
                out.dies(body, &owns, id, at);
            }
        }
        out
    }

    /// `e`'s value is dropped once `at` has been evaluated.
    fn dies(&mut self, body: &Body, owns: &dyn Fn(&Ty) -> bool, e: ExprId, at: ExprId) {
        let ty = body.ty(e);
        if owns(ty) {
            let tys = self.after.entry(at).or_default();
            if !tys.contains(ty) {
                tys.push(ty.clone());
            }
        }
    }

    /// What dies as the statement `s` ends: the value an assignment replaced; and what a `for`
    /// walked, where it holds that itself, `for &x in make()` or `for x in xs`.
    pub fn at_end(&self, body: &Body, s: StmtId) -> Vec<Ty> {
        let own = self.replaced.get(&s).into_iter().chain(self.walked.get(&s));
        let mut out: Vec<Ty> = own.cloned().collect();
        if let StmtKind::For { subject, bindings, .. } = &body.stmt(s).kind {
            out.extend(self.after.get(subject).into_iter().flatten().cloned());
            let own = bindings.iter().flatten().filter(|l| owns_any(&body.local(**l).ty));
            out.extend(own.map(|l| body.local(*l).ty.clone()));
        }
        out
    }

    /// Every type the body may drop a value of.
    pub fn types<'a>(&'a self, body: &'a Body) -> impl Iterator<Item = &'a Ty> {
        self.after
            .values()
            .flatten()
            .chain(self.replaced.values())
            .chain(self.walked.values())
            .chain(self.locals.iter().map(|l| &body.local(*l).ty))
    }
}

/// Whether a value of `ty` dies with something to run. A type parameter may.
fn owns(table: &TypeTable, ty: &Ty) -> bool {
    match ty {
        Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. } | Ty::ConstSlice(_) => false,
        Ty::Optional(i) | Ty::Fallible(i) => owns(table, i),
        Ty::Array { elem, .. } => owns(table, elem),
        Ty::Tuple(parts) => parts.iter().any(|t| owns(table, t)),
        // An `own` pointer is released by the `drop` its struct has, not by itself (DZ0412).
        Ty::Fn { .. } | Ty::OwnPtr { .. } => false,
        _ => ty.has_params() || table.needs_drop(ty),
    }
}

/// Whether a binding of type `ty` is the value itself.
fn owns_any(ty: &Ty) -> bool {
    !matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. })
}

/// Whether `e` makes the value it is, rather than naming a place that holds one.
fn makes(body: &Body, table: &TypeTable, e: ExprId) -> bool {
    // `xs[i]` through `Index` is the element, where it is.
    if let ExprKind::Call { callee: Callee::Method { owner, name, .. }, .. } = &body.expr(e).kind {
        if (name == "index" || name == "index_mut")
            && ["Index", "IndexMut"].iter().any(|t| table.prelude_trait_named(t) == Some(*owner))
        {
            return false;
        }
    }
    body.is_clone(e)
        || matches!(
            body.expr(e).kind,
            ExprKind::Call { .. }
                | ExprKind::StructLit { .. }
                | ExprKind::UnionVariant { .. }
                | ExprKind::Tuple(_)
                | ExprKind::ArrayLit(_)
                | ExprKind::Block(_)
                | ExprKind::If { .. }
                | ExprKind::IfLet { .. }
                | ExprKind::Switch { .. }
                | ExprKind::Or { .. }
                | ExprKind::Formatted { .. }
        )
}

/// Whether none of `before`, a constructor's statements, assigns the field `target` names.
fn first_to(body: &Body, before: &[StmtId], target: ExprId) -> bool {
    let field = |e: ExprId| match body.expr(e).kind {
        ExprKind::Field { base, index } => match body.expr(base).kind {
            ExprKind::Local(l) if body.local(l).name == "self" => Some(index),
            _ => None,
        },
        _ => None,
    };
    let Some(index) = field(target) else { return false };
    !before.iter().any(|s| match &body.stmt(*s).kind {
        StmtKind::Assign { target, .. } => field(*target) == Some(index),
        // One within a branch or a loop.
        StmtKind::Let { .. } | StmtKind::LetTuple { .. } => false,
        _ => true,
    })
}

/// The blocks an expression runs, within this body.
fn blocks_of(kind: &ExprKind) -> Vec<BlockId> {
    match kind {
        ExprKind::Block(b) => vec![*b],
        ExprKind::If { then, else_branch, .. } | ExprKind::IfLet { then, else_branch, .. } => {
            std::iter::once(*then).chain(*else_branch).collect()
        }
        ExprKind::Switch { arms, default, .. } => {
            arms.iter().map(|a| a.body).chain(*default).collect()
        }
        ExprKind::Formatted { body, .. } => vec![*body],
        ExprKind::Or { clause: hir::OrClause::Block { body, .. }, .. } => vec![*body],
        _ => Vec::new(),
    }
}

/// Whether `l` is moved out whole on every path through `block`, and out of it.
fn moved_in_block(body: &Body, block: BlockId, l: LocalId) -> bool {
    moved_after(body, &body.block(block).stmts, l)
}

fn moved_after(body: &Body, stmts: &[StmtId], l: LocalId) -> bool {
    for &s in stmts {
        if moved_by(body, s, l) {
            return true;
        }
        if leaves(body, s, l, 0) {
            return false;
        }
    }
    false
}

/// Whether the statement moves `l` out whichever way it runs.
fn moved_by(body: &Body, s: StmtId, l: LocalId) -> bool {
    match &body.stmt(s).kind {
        StmtKind::Let { init: Some(e), .. } | StmtKind::LetTuple { init: e, .. } => {
            moves(body, *e, l)
        }
        // A block's last value, which it hands on.
        StmtKind::Expr(e) => moves(body, *e, l) || is_local(body, *e, l),
        StmtKind::Assign { target, value, .. } => moves(body, *value, l) || moves(body, *target, l),
        StmtKind::For { subject, .. } => moves(body, *subject, l),
        StmtKind::While { cond, .. } => moves(body, *cond, l),
        StmtKind::Parallel { calls, .. } => calls.iter().any(|c| moves(body, *c, l)),
        _ => false,
    }
}

fn is_local(body: &Body, e: ExprId, l: LocalId) -> bool {
    matches!(body.expr(e).kind, ExprKind::Local(x) if x == l)
}

fn moves(body: &Body, e: ExprId, l: LocalId) -> bool {
    match &body.expr(e).kind {
        ExprKind::Move(inner) if is_local(body, *inner, l) => true,
        ExprKind::Return(Some(v)) if is_local(body, *v, l) => true,
        ExprKind::Or { operand, .. } => moves(body, *operand, l),
        ExprKind::Binary { op: hir::BinaryOp::And | hir::BinaryOp::Or, lhs, .. } => {
            moves(body, *lhs, l)
        }
        ExprKind::If { cond, then, else_branch } => {
            moves(body, *cond, l)
                || (moved_in_block(body, *then, l)
                    && else_branch.is_some_and(|b| moved_in_block(body, b, l)))
        }
        ExprKind::IfLet { operand, then, else_branch, .. } => {
            moves(body, *operand, l)
                || (moved_in_block(body, *then, l)
                    && else_branch.is_some_and(|b| moved_in_block(body, b, l)))
        }
        ExprKind::Switch { subject, arms, default } => {
            moves(body, *subject, l)
                || (!arms.is_empty()
                    // An enum's or a union's arms cover it, or the check refused it.
                    && default.map_or(arms.iter().all(|a| a.values.is_empty()), |b| {
                        moved_in_block(body, b, l)
                    })
                    && arms.iter().all(|a| moved_in_block(body, a.body, l)))
        }
        ExprKind::Block(b) => moved_in_block(body, *b, l),
        ExprKind::Closure { .. } => false,
        _ => crate::release::children(body, e).into_iter().any(|c| moves(body, c, l)),
    }
}

/// Whether the statement may leave its block some way that does not take `l` with it.
fn leaves(body: &Body, s: StmtId, l: LocalId, loops: u32) -> bool {
    let block =
        |b: BlockId, loops: u32| body.block(b).stmts.iter().any(|s| leaves(body, *s, l, loops));
    let e = |e: ExprId| expr_leaves(body, e, l, loops);
    match &body.stmt(s).kind {
        StmtKind::Let { init, .. } => init.is_some_and(e),
        StmtKind::LetTuple { init, .. } => e(*init),
        StmtKind::Assign { target, value, .. } => e(*target) || e(*value),
        StmtKind::Expr(x) => e(*x),
        StmtKind::While { cond, body: b, .. } => e(*cond) || block(*b, loops + 1),
        StmtKind::For { subject, body: b, .. } => e(*subject) || block(*b, loops + 1),
        StmtKind::Parallel { calls, .. } => calls.iter().any(|c| e(*c)),
        StmtKind::Defer(_) | StmtKind::Item(_) | StmtKind::Error => false,
    }
}

fn expr_leaves(body: &Body, e: ExprId, l: LocalId, loops: u32) -> bool {
    let kind = &body.expr(e).kind;
    match kind {
        ExprKind::Return(v) if !v.is_some_and(|v| moves(body, v, l) || is_local(body, v, l)) => {
            return true
        }
        ExprKind::Break(label) | ExprKind::Continue(label) if loops == 0 || label.is_some() => {
            return true
        }
        ExprKind::Closure { .. } => return false,
        _ => {}
    }
    crate::release::children(body, e).into_iter().any(|c| expr_leaves(body, c, l, loops))
        || blocks_of(kind)
            .into_iter()
            .any(|b| body.block(b).stmts.iter().any(|s| leaves(body, *s, l, loops)))
}
