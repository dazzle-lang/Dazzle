//! The temporaries a body's `&` makes, given a local each (T-0767).
//!
//! `&make()` and `&[1, 2]` refer to a value that is no place, held to the end of the block it
//! is written in (spec §14.2). The analysis follows views by the local they point into, and
//! ends each local with its block, so a temporary with no local was one it never ended: a
//! slice of one, stored in a variable of an outer block, was read after its storage was gone.

use std::borrow::Cow;

use dz_hir::ty::Ty;
use dz_hir::{Body, ExprId, ExprKind, Local, LocalId, LocalKind};
use dz_span::SourceMap;

/// `body`, with a local for each temporary its `&`s hold. Borrowed where there is none,
/// which is most bodies.
pub fn with_held<'a>(body: &'a Body, map: &SourceMap) -> Cow<'a, Body> {
    let held: Vec<(ExprId, ExprId)> = body
        .exprs
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match e.kind {
            // One a formatting macro made ends with its statement, which keeps no view.
            ExprKind::Ref { place, temporary: false, .. } if made(body, place) => {
                Some((ExprId(i as u32), place))
            }
            _ => None,
        })
        .collect();
    if held.is_empty() {
        return Cow::Borrowed(body);
    }
    let mut body = body.clone();
    for (reference, value) in held {
        let e = body.expr(value);
        let (span, ty) = (e.span, e.ty.clone());
        let id = LocalId(body.locals.len() as u32);
        let name = shown(map.get(body.file).text().get(span.range()));
        body.locals.push(Local { name, ty, mutable: false, span, kind: LocalKind::Let });
        body.held.push((reference, id));
    }
    Cow::Owned(body)
}

/// Whether `e` makes a value that nothing else holds. A view is not one: `&` of it refers to
/// what it does (spec §5.2).
fn made(body: &Body, e: ExprId) -> bool {
    if super::points(body.ty(e)) {
        return false;
    }
    match body.expr(e).kind {
        // A constant is its value, computed where it is used. An array of literals is the
        // exception, one object that outlives every view (T-0438); of anything else it is
        // built at each use too, which is T-0769's.
        ExprKind::Const(_) | ExprKind::AssocConst { .. } => !matches!(body.ty(e), Ty::Array { .. }),
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Char(_)
        | ExprKind::Null
        | ExprKind::NoneOpt
        | ExprKind::Unary { .. }
        | ExprKind::Binary { .. }
        | ExprKind::Cast { .. }
        | ExprKind::Range { .. }
        | ExprKind::StructLit { .. }
        | ExprKind::Tuple(_)
        | ExprKind::ArrayLit(_)
        | ExprKind::Call { .. }
        | ExprKind::Formatted { .. }
        | ExprKind::Block(_)
        | ExprKind::If { .. }
        | ExprKind::IfLet { .. }
        | ExprKind::Switch { .. }
        | ExprKind::Or { .. } => true,
        _ => false,
    }
}

/// What a message calls it: the value as it is written, `[1, 2]`, when that is short.
fn shown(text: Option<&str>) -> String {
    match text {
        Some(t) if !t.is_empty() && t.len() <= 32 && !t.contains(['\n', '\r', '`']) => t.to_owned(),
        _ => "a temporary".to_owned(),
    }
}
