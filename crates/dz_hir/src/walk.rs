//! What is under an expression, for a pass that asks something of all of it.

use crate::{BlockId, Body, Callee, ExprId, ExprKind, OrClause, StmtId, StmtKind};

/// What is still to be looked at, the last first.
enum Next {
    Expr(ExprId),
    Block(BlockId),
    Stmt(StmtId),
}

/// `e` and everything under it, blocks included, each once. A closure's body is not: it runs
/// when the closure is called.
pub fn subtree(body: &Body, e: ExprId) -> Vec<ExprId> {
    under(body, vec![Next::Expr(e)])
}

/// Every expression of the block `b`.
pub fn block_exprs(body: &Body, b: BlockId) -> Vec<ExprId> {
    under(body, vec![Next::Block(b)])
}

/// Every statement of the block `b`, those of the blocks in it included.
pub fn block_stmts(body: &Body, b: BlockId) -> Vec<StmtId> {
    let mut blocks = vec![b];
    blocks.extend(block_exprs(body, b).into_iter().flat_map(|e| blocks_of(body, e)));
    let mut out = Vec::new();
    while let Some(b) = blocks.pop() {
        for &s in &body.block(b).stmts {
            let mut s = s;
            out.push(s);
            while let StmtKind::Defer(inner) = &body.stmt(s).kind {
                s = *inner;
                out.push(s);
            }
            if let StmtKind::While { body: b, .. } | StmtKind::For { body: b, .. } =
                &body.stmt(s).kind
            {
                blocks.push(*b);
            }
        }
    }
    out
}

/// Every expression of the statement `s`.
pub fn stmt_exprs(body: &Body, s: StmtId) -> Vec<ExprId> {
    under(body, vec![Next::Stmt(s)])
}

fn under(body: &Body, mut next: Vec<Next>) -> Vec<ExprId> {
    let mut out = Vec::new();
    while let Some(n) = next.pop() {
        match n {
            Next::Expr(e) => {
                out.push(e);
                next.extend(blocks_of(body, e).into_iter().map(Next::Block));
                next.extend(children(body, e).into_iter().rev().map(Next::Expr));
            }
            Next::Block(b) => next.extend(body.block(b).stmts.iter().rev().map(|s| Next::Stmt(*s))),
            Next::Stmt(s) => match &body.stmt(s).kind {
                StmtKind::Let { init, .. } => next.extend(init.iter().map(|e| Next::Expr(*e))),
                StmtKind::LetTuple { init: e, .. } | StmtKind::Expr(e) => next.push(Next::Expr(*e)),
                StmtKind::Assign { target, value, .. } => {
                    next.extend([Next::Expr(*value), Next::Expr(*target)])
                }
                StmtKind::While { cond: e, body: b, .. } => {
                    next.extend([Next::Block(*b), Next::Expr(*e)])
                }
                StmtKind::For { subject, body: b, one_of, .. } => {
                    next.extend([Next::Block(*b), Next::Expr(*subject)]);
                    next.extend(one_of.iter().flat_map(|(a, b)| [Next::Expr(*a), Next::Expr(*b)]));
                }
                StmtKind::Defer(inner) => next.push(Next::Stmt(*inner)),
                StmtKind::Parallel { calls, .. } => {
                    next.extend(calls.iter().rev().map(|c| Next::Expr(*c)))
                }
                StmtKind::Item(_) | StmtKind::Error => {}
            },
        }
    }
    out
}

/// The blocks directly under `e`.
pub fn blocks_of(body: &Body, e: ExprId) -> Vec<BlockId> {
    match &body.expr(e).kind {
        ExprKind::Block(b) => vec![*b],
        ExprKind::If { then, else_branch, .. } | ExprKind::IfLet { then, else_branch, .. } => {
            let mut v = vec![*then];
            v.extend(else_branch.iter().copied());
            v
        }
        ExprKind::Switch { arms, default, .. } => {
            let mut v: Vec<BlockId> = arms.iter().map(|a| a.body).collect();
            v.extend(default.iter().copied());
            v
        }
        ExprKind::Formatted { body: b, .. } => vec![*b],
        ExprKind::Or { clause: OrClause::Block { body: b, .. }, .. } => vec![*b],
        _ => Vec::new(),
    }
}

/// The expressions directly under `e`, not counting the blocks it holds.
pub fn children(body: &Body, e: ExprId) -> Vec<ExprId> {
    use ExprKind as K;
    match &body.expr(e).kind {
        K::Field { base, .. }
        | K::TupleIndex { base, .. }
        | K::Deref(base)
        | K::Len(base)
        | K::DataPtr(base)
        | K::Move(base)
        | K::Spread { base, .. }
        | K::Ref { place: base, .. }
        | K::Unary { operand: base, .. }
        | K::Cast { operand: base, .. } => vec![*base],
        K::Index { base, index } => vec![*base, *index],
        K::SliceRange { base, start, end } => {
            [Some(base), start.as_ref(), end.as_ref()].into_iter().flatten().copied().collect()
        }
        K::Binary { lhs, rhs, .. } => vec![*lhs, *rhs],
        K::Range { start, end, .. } => [start, end].into_iter().flatten().copied().collect(),
        K::StructLit { fields, .. } | K::UnionVariant { payload: fields, .. } => {
            fields.iter().flatten().copied().collect()
        }
        K::Tuple(parts)
        | K::ArrayLit(parts)
        | K::Expanded(parts)
        | K::Closure { env: parts, .. }
        | K::Builtin { args: parts, .. }
        | K::Intrinsic { args: parts, .. }
        | K::Formatted { args: parts, .. } => parts.clone(),
        K::Expand { over, pattern, .. } => over.iter().copied().chain([*pattern]).collect(),
        K::Call { callee, args } => {
            let mut out = match callee {
                Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => vec![*recv],
                Callee::Value(v) => vec![*v],
                _ => Vec::new(),
            };
            out.extend(args.iter().copied());
            out
        }
        K::If { cond, .. } => vec![*cond],
        K::IfLet { operand, .. } => vec![*operand],
        K::Switch { subject, arms, .. } => {
            let mut out = vec![*subject];
            out.extend(arms.iter().flat_map(|a| a.values.iter().copied()));
            out
        }
        K::Guarded { init, value, .. } => vec![*init, *value],
        K::Or { operand, clause } => match clause {
            OrClause::Value(v) => vec![*operand, *v],
            _ => vec![*operand],
        },
        K::Return(Some(v)) => vec![*v],
        _ => Vec::new(),
    }
}
