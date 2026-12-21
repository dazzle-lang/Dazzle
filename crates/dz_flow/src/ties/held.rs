//! The temporaries a body takes views of, given a local each (T-0767).
//!
//! `&make()`, `&make().x`, `make()[0..2]` and `&[1, 2]` view a value that is no place, held to
//! the end of the block it is written in (spec §14.2). The analysis follows views by the local
//! they point into, and ends each local with its block, so a temporary with no local was one
//! it never ended: a slice of one, stored in a variable of an outer block, was read after its
//! storage was gone. Which values are temporaries is `dz_check::storage`'s to say, which the
//! C is written from too.

use std::borrow::Cow;

use dz_check::storage::temporary_root;
use dz_check::TypeTable;
use dz_hir::ty::Ty;
use dz_hir::{Body, ExprId, ExprKind, Hir, Local, LocalId, LocalKind};
use dz_span::SourceMap;

/// `body`, with a local for each temporary it takes a view of. Borrowed where there is none,
/// which is most bodies.
pub fn with_held<'a>(
    body: &'a Body,
    hir: &Hir,
    table: &TypeTable,
    map: &SourceMap,
) -> Cow<'a, Body> {
    let root = |e: ExprId| temporary_root(hir, table, body, e);
    let mut held: Vec<(ExprId, ExprId)> = Vec::new();
    for (i, e) in body.exprs.iter().enumerate() {
        let id = ExprId(i as u32);
        let value = match e.kind {
            // One a formatting macro made ends with its statement, which keeps no view.
            ExprKind::Ref { place, temporary: false, .. } => root(place),
            ExprKind::SliceRange { base, .. } if matches!(body.ty(base), Ty::Array { .. }) => {
                root(base)
            }
            ExprKind::Const(_) | ExprKind::AssocConst { .. }
                if matches!(e.ty, Ty::Array { .. }) =>
            {
                root(id)
            }
            _ => None,
        };
        // A constant is held where it is named, whatever views it.
        let constant = |v: ExprId| {
            matches!(body.expr(v).kind, ExprKind::Const(_) | ExprKind::AssocConst { .. })
                && matches!(body.ty(v), Ty::Array { .. })
        };
        if let Some(value) = value.filter(|v| *v == id || !constant(*v)) {
            held.push((id, value));
        }
    }
    if held.is_empty() {
        return Cow::Borrowed(body);
    }
    let mut body = body.clone();
    for (viewer, value) in held {
        let e = body.expr(value);
        let (span, ty) = (e.span, e.ty.clone());
        let id = LocalId(body.locals.len() as u32);
        let name = shown(map.get(body.file).text().get(span.range()));
        body.locals.push(Local { name, ty, mutable: false, span, kind: LocalKind::Let });
        body.held.push((viewer, id));
    }
    Cow::Owned(body)
}

/// What a message calls it: the value as it is written, `[1, 2]`, when that is short.
fn shown(text: Option<&str>) -> String {
    match text {
        Some(t) if !t.is_empty() && t.len() <= 32 && !t.contains(['\n', '\r', '`']) => t.to_owned(),
        _ => "a temporary".to_owned(),
    }
}
