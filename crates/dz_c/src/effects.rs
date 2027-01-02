//! Loops with no effect (T-0255). C lets an optimiser assume that a loop which does
//! nothing the program could see ends (C11 6.8.5p6), and Dazzle runs a loop as written
//! (D-0094, T-0133): `while x < 10 {}` with `x` unchanged hangs. GCC and Clang are told so
//! with `-fno-finite-loops`. `cl.exe` has no such flag, so a `while` or `loop` these find no
//! effect in starts with `DZ_LOOP_ALIVE()`: a compiler barrier there, nothing elsewhere. A
//! barrier in every loop would keep `cl.exe` from vectorising ordinary ones.
//!
//! An effect is a call of any kind (a function, a method, a macro, `println`), or a store to
//! anything but a local of the function. Every other node is looked through. Where these are
//! unsure, they answer no effect: a barrier too many costs a little speed under `cl.exe`; one
//! too few is a loop that is not run.

use dz_hir::ty::Ty;
use dz_hir::{self as hir, BlockId, ExprId, StmtId};

pub(crate) fn block_effects(body: &hir::Body, block: BlockId) -> bool {
    body.block(block).stmts.iter().any(|s| stmt_effects(body, *s))
}

fn stmt_effects(body: &hir::Body, s: StmtId) -> bool {
    let any = |e: &Option<ExprId>| e.is_some_and(|e| expr_effects(body, e));
    match &body.stmt(s).kind {
        hir::StmtKind::Let { init, .. } => any(init),
        hir::StmtKind::LetTuple { init, .. } => expr_effects(body, *init),
        hir::StmtKind::Assign { target, value, .. } => {
            !local_place(body, *target) || expr_effects(body, *target) || expr_effects(body, *value)
        }
        hir::StmtKind::Expr(e) => expr_effects(body, *e),
        hir::StmtKind::While { cond, body: b, .. } => {
            expr_effects(body, *cond) || block_effects(body, *b)
        }
        // A counting loop over a range ends; any other subject is iterated through calls.
        // A `parallel for` starts and joins threads.
        hir::StmtKind::For { subject, body: b, parallel, .. } => {
            *parallel
                || !matches!(body.expr(*subject).kind, hir::ExprKind::Range { .. })
                || expr_effects(body, *subject)
                || block_effects(body, *b)
        }
        hir::StmtKind::Defer(inner) => stmt_effects(body, *inner),
        // Threads that are started and joined.
        hir::StmtKind::Parallel { .. } => true,
        hir::StmtKind::Item(_) | hir::StmtKind::Error => false,
    }
}

/// A local of the function, or a part of one, not reached through a reference or pointer.
fn local_place(body: &hir::Body, e: ExprId) -> bool {
    match &body.expr(e).kind {
        hir::ExprKind::Local(l) => !matches!(body.local(*l).ty, Ty::Ref { .. }),
        hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
            local_place(body, *base)
        }
        _ => false,
    }
}

pub(crate) fn expr_effects(body: &hir::Body, e: ExprId) -> bool {
    use hir::ExprKind as K;
    let one = |e: ExprId| expr_effects(body, e);
    let opt = |e: &Option<ExprId>| e.is_some_and(one);
    let all = |es: &[ExprId]| es.iter().any(|e| one(*e));
    let fields = |fs: &[Option<ExprId>]| fs.iter().any(opt);
    let blk = |b: &Option<BlockId>| b.is_some_and(|b| block_effects(body, b));
    match &body.expr(e).kind {
        // `x.wrapping_add(1)` is a sum, as `x + 1` is.
        K::Call { callee: hir::Callee::Method { recv, name, .. }, args }
            if name.starts_with("wrapping_") && matches!(body.expr(*recv).ty, Ty::Int(_)) =>
        {
            one(*recv) || all(args)
        }
        // A type parameter's defaults may run a constructor.
        K::Call { .. }
        | K::Builtin { .. }
        | K::Formatted { .. }
        | K::Guarded { .. }
        | K::Defaults => true,
        K::Error
        | K::SpreadRest { .. }
        | K::Int(_)
        | K::Float(_)
        | K::Bool(_)
        | K::Char(_)
        | K::Str(_)
        | K::Null
        | K::NoneOpt
        | K::Local(_)
        | K::Const(_)
        | K::Static(_)
        | K::AssocConst { .. }
        | K::FnItem { .. }
        | K::MethodItem { .. }
        | K::EnumVariant { .. }
        | K::Break(_)
        | K::Continue(_)
        | K::TypeQuery { .. }
        | K::Reflect { .. }
        | K::Fields { .. }
        | K::FieldIndex(_)
        | K::FieldName(_)
        | K::DefaultArg(_) => false,
        K::Field { base, .. }
        | K::TupleIndex { base, .. }
        | K::Deref(base)
        | K::Len(base)
        | K::DataPtr(base)
        | K::Move(base)
        | K::Spread { base, .. }
        | K::Cast { operand: base, .. }
        | K::Unary { operand: base, .. }
        | K::Ref { place: base, .. } => one(*base),
        K::Index { base, index } => one(*base) || one(*index),
        K::SliceRange { base, start, end } => one(*base) || opt(start) || opt(end),
        K::Binary { lhs, rhs, .. } => one(*lhs) || one(*rhs),
        K::Range { start, end, .. } => opt(start) || opt(end),
        K::StructLit { fields: fs, .. } | K::UnionVariant { payload: fs, .. } => fields(fs),
        K::Tuple(es)
        | K::ArrayLit(es)
        | K::Expanded(es)
        | K::Closure { env: es, .. }
        | K::Intrinsic { args: es, .. } => all(es),
        K::Expand { .. } => true,
        K::Return(v) => opt(v),
        K::Block(b) => block_effects(body, *b),
        K::If { cond, then, else_branch } => {
            one(*cond) || block_effects(body, *then) || blk(else_branch)
        }
        K::IfLet { operand, then, else_branch, .. } => {
            one(*operand) || block_effects(body, *then) || blk(else_branch)
        }
        K::Switch { subject, arms, default } => {
            one(*subject)
                || arms.iter().any(|a| all(&a.values) || block_effects(body, a.body))
                || blk(default)
        }
        K::Or { operand, clause } => {
            one(*operand)
                || match clause {
                    hir::OrClause::Value(v) => one(*v),
                    hir::OrClause::Block { body: b, .. } => block_effects(body, *b),
                    hir::OrClause::Ignore => false,
                    // It panics, a call, in every build that checks it.
                    hir::OrClause::Unreachable => true,
                }
        }
    }
}
