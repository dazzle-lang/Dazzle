//! The temporaries a body takes views of, given a local each (T-0767).
//!
//! `&make()`, `&make().x`, `make()[0..2]` and `&[1, 2]` view a value that is no place, held to
//! the end of the block it is written in (spec §14.2). The analysis follows views by the local
//! they point into, and ends each local with its block, so a temporary with no local was one
//! it never ended: a slice of one, stored in a variable of an outer block, was read after its
//! storage was gone. Which values are temporaries is `dz_check::storage`'s to say, which the
//! C is written from too.
//!
//! A value used where it is made, `make()` in `make().first()`, dies sooner, with its
//! statement, and has a local too: a view into one, `let x = make().first() or return`, was
//! one of nothing, and read after its owner was dropped. One with no drop has only its
//! storage to lose, a C local of its block.

use std::borrow::Cow;

use dz_check::storage::{hands_on_places, object_of_a_copy, temporary_root};
use dz_check::TypeTable;
use dz_hir::ty::Ty;
use dz_hir::{Body, Callee, ExprId, ExprKind, Hir, Local, LocalId, LocalKind, StmtKind};
use dz_resolve::Resolution;
use dz_span::SourceMap;

use super::body::{call_signature, sliced_args};
use crate::drop_points::takes_iterator;

/// `body`, with a local for each temporary it takes a view of. Borrowed where there is none,
/// which is most bodies.
pub fn with_held<'a>(
    body: &'a Body,
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    map: &SourceMap,
) -> Cow<'a, Body> {
    let root = |e: ExprId| temporary_root(hir, table, body, e);
    let mut held: Vec<(ExprId, ExprId)> = Vec::new();
    for (i, e) in body.exprs.iter().enumerate() {
        let id = ExprId(i as u32);
        let value = match e.kind {
            // One a formatting macro made ends with its statement, which keeps no view.
            ExprKind::Ref { place, temporary: false, mutable } => {
                let view = || mutable.then(|| view_made(body, &root, place)).flatten();
                root(place).or_else(view)
            }
            ExprKind::SliceRange { base, .. } if matches!(body.ty(base), Ty::Array { .. }) => {
                root(base)
            }
            ExprKind::Const(_) | ExprKind::AssocConst { .. }
                if matches!(e.ty, Ty::Array { .. }) =>
            {
                root(id)
            }
            // A trait object of a text that is kept nowhere C can say is of a copy.
            ExprKind::Cast { .. } => object_of_a_copy(table, res, body, id),
            // The captures of a closure, where one is a view, which the closure is in what it
            // views through and not in the local (T-1214).
            ExprKind::Closure { ref env, .. } if env.iter().any(|c| captures_view(body, *c)) => {
                Some(id)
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
    let made = used_where_made(body, hir, table, res, &held);
    if held.is_empty() && made.is_empty() {
        return Cow::Borrowed(body);
    }
    let mut body = body.clone();
    let local = |body: &mut Body, value: ExprId| {
        let copied = body.is_clone(value);
        let e = body.expr(value);
        let (span, ty) = (e.span, e.ty.clone());
        let id = LocalId(body.locals.len() as u32);
        let mut name = shown(map.get(body.file).text().get(span.range()));
        // A `.clone()` is written where its receiver is, so it is not the receiver it names.
        if copied && name != UNNAMED && !name.ends_with(".clone()") {
            name.push_str(".clone()");
        }
        body.locals.push(Local { name, ty, mutable: false, span, kind: LocalKind::Let });
        id
    };
    for (viewer, value) in held {
        let id = local(&mut body, value);
        // The copy an object is of, and not the reference to what was copied.
        if let (ExprKind::Cast { .. }, Ty::Ref { inner, .. }) =
            (&body.expr(viewer).kind, body.ty(value))
        {
            let ty = (**inner).clone();
            let of = &mut body.locals[id.index()];
            of.ty = ty;
            if of.name != UNNAMED {
                of.name = format!("a copy of {}", of.name.trim_start_matches('&'));
            }
        }
        body.held.push((viewer, id));
    }
    for value in made {
        let id = local(&mut body, value);
        body.made.push((value, id));
    }
    Cow::Owned(body)
}

/// Whether the capture `e`, the reference a closure keeps, is of a view, or of a place reached
/// through one: `self.x`, or what a closure around it captured.
pub(super) fn captures_view(body: &Body, e: ExprId) -> bool {
    let ExprKind::Ref { place, .. } = body.expr(e).kind else { return true };
    let ExprKind::Local(local) = body.expr(place).kind else { return true };
    // `self` is typed as the value and is always lent (spec §7.3).
    body.local(local).name == "self" || super::points(body.ty(place))
}

/// The slice, text or closure `place` makes where a reference to it is taken, `&mut xs[..]` as a
/// `&mut &mut []T`, or the temporary it is a part of. A view of something else is a value too,
/// kept in a variable of the C's that the reference refers to, and what is written through the
/// reference is kept there (T-1136); `temporary_root` tells of what owns its storage alone.
fn view_made(
    body: &Body,
    root: &impl Fn(ExprId) -> Option<ExprId>,
    place: ExprId,
) -> Option<ExprId> {
    let by_value =
        |e: ExprId| !matches!(body.ty(e), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
    let view =
        matches!(body.ty(place), Ty::Slice { .. } | Ty::Str | Ty::CStr | Ty::Fn { view: true, .. });
    if !view {
        return None;
    }
    match body.expr(place).kind {
        ExprKind::Field { base, .. }
        | ExprKind::TupleIndex { base, .. }
        | ExprKind::Index { base, .. } => {
            let part = by_value(base) && !matches!(body.ty(base), Ty::Slice { .. });
            part.then(|| root(base).or_else(|| view_made(body, root, base))).flatten()
        }
        ExprKind::SliceRange { .. }
        | ExprKind::Str(_)
        | ExprKind::Closure { .. }
        | ExprKind::Cast { .. }
        | ExprKind::Call { .. }
        | ExprKind::Builtin { .. }
        | ExprKind::Block(_)
        | ExprKind::If { .. }
        | ExprKind::IfLet { .. }
        | ExprKind::Switch { .. }
        | ExprKind::Or { .. } => Some(place),
        _ => None,
    }
}

/// The values `body` calls a method on, takes a part of, binds a part of by reference,
/// `if let &x = make()`, or gives a call as a slice, where it makes them: each is a temporary,
/// which what is `in` it dies with. Not one already `held` to the end of its block, nor a view,
/// which is no place of its own.
fn used_where_made(
    body: &Body,
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    held: &[(ExprId, ExprId)],
) -> Vec<ExprId> {
    let mut out: Vec<ExprId> = Vec::new();
    let refers = |l: LocalId| matches!(body.local(l).ty, Ty::Ref { .. });
    // An array a `for` walks is its own iterator.
    let walked = body.stmts.iter().filter_map(|s| match s.kind {
        StmtKind::For { subject, .. } if matches!(body.ty(subject), Ty::Array { .. }) => {
            Some(subject)
        }
        _ => None,
    });
    // An iterator that owns something is the loop's, moved in from a place too, and is dropped as it
    // ends (T-0992).
    let taken = body.stmts.iter().filter_map(|s| match s.kind {
        StmtKind::For { subject, .. } => Some(subject),
        _ => None,
    });
    out.extend(taken.filter(|&s| {
        let ty = body.ty(s);
        takes_iterator(ty) && table.needs_drop(ty) && !held.iter().any(|(_, v)| *v == s)
    }));
    let used = body.exprs.iter().filter_map(|e| {
        let used = match e.kind {
            ExprKind::Call {
                callee: Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. },
                ..
            } => recv,
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Index { base, .. }
            | ExprKind::SliceRange { base, .. } => base,
            ExprKind::DataPtr(base) => base,
            ExprKind::IfLet { binding, operand, .. } if refers(binding) => operand,
            ExprKind::Switch { subject, ref arms, .. }
                if arms.iter().any(|a| a.binding.is_some_and(refers)) =>
            {
                subject
            }
            _ => return None,
        };
        Some(used)
    });
    // An array made where a call wants a slice, `pick([1, 2])`: what the call gives back may be
    // into it (T-1205).
    let sliced = body.exprs.iter().enumerate().flat_map(|(i, e)| match &e.kind {
        ExprKind::Call { callee, args, .. } => {
            sliced_args(body, callee, args, ExprId(i as u32), table, res)
                .into_iter()
                .map(|a| args[a])
                .collect()
        }
        ExprKind::Builtin { name, args } if name == "str_from_utf8" => args.clone(),
        _ => Vec::new(),
    });
    // An `if` that only says which array is meant makes none, and the slice is of that one.
    let sliced = sliced.filter(|&a| !hands_on_places(hir, table, body, a, body.expr(a).span));
    // One of references, or of view structs, which may hold one, is a place for them (T-1136).
    let of_refs = |e: ExprId| {
        let elem = |t: &Ty| match t {
            Ty::Array { elem, .. } => Some((**elem).clone()),
            _ => None,
        };
        let mut ty = elem(body.ty(e));
        while let Some(inner) = ty.as_ref().and_then(elem) {
            ty = Some(inner);
        }
        ty.is_some_and(|t| !matches!(t, Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::CStr))
    };
    let walked: Vec<ExprId> = walked.collect();
    let lent = views_lent(body, table, res);
    for used in used.chain(walked.iter().copied()).chain(sliced) {
        let makes = body.is_clone(used)
            || matches!(
                body.expr(used).kind,
                ExprKind::Call { .. }
                    | ExprKind::Formatted { .. }
                    | ExprKind::StructLit { .. }
                    | ExprKind::UnionVariant { .. }
                    | ExprKind::ArrayLit(_)
                    | ExprKind::Tuple(_)
                    | ExprKind::Block(_)
                    | ExprKind::If { .. }
                    | ExprKind::IfLet { .. }
                    | ExprKind::Switch { .. }
                    | ExprKind::Or { .. }
            );
        if makes
            && !matches!(
                body.ty(used),
                Ty::Void
                    | Ty::Never
                    | Ty::Ref { .. }
                    | Ty::Ptr { .. }
                    | Ty::OwnPtr { .. }
                    | Ty::Slice { .. }
                    | Ty::ConstSlice(_)
                    | Ty::Str
                    | Ty::ConstStr
                    | Ty::CStr
            )
            && (table.needs_drop(body.ty(used))
                || !table.placed_as_view(body.ty(used))
                || walked.contains(&used) && of_refs(used)
                || lent.contains(&used))
            && !held.iter().any(|(_, value)| *value == used)
            && !out.contains(&used)
        {
            out.push(used);
        }
    }
    out
}

/// The view structs a method is called on where they are made, whose place what it gives back may refer
/// to, or which it stores a view in: `Cursor{ … }.over(s).seek(2)` (T-1140).
fn views_lent(body: &Body, table: &TypeTable, res: &Resolution) -> Vec<ExprId> {
    let lent = |(i, e): (usize, &dz_hir::Expr)| {
        let ExprKind::Call { callee, args, .. } = &e.kind else { return None };
        let (Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. }) = callee else {
            return None;
        };
        let Ty::Named { sym, .. } = body.ty(*recv) else { return None };
        if !table.is_view_struct(*sym) {
            return None;
        }
        let mut ret = &e.ty;
        while let Ty::Optional(inner) | Ty::Fallible(inner) = ret {
            ret = inner;
        }
        let refers = matches!(ret, Ty::Ref { inner, .. } if table.placed_as_view(inner));
        let stores = || {
            call_signature(body, callee, args, ExprId(i as u32), table, res)
                .is_none_or(|s| !s.sig.sends.is_empty())
        };
        (refers || stores()).then_some(*recv)
    };
    body.exprs.iter().enumerate().filter_map(lent).collect()
}

/// What a message calls a temporary too long to show.
pub(super) const UNNAMED: &str = "a temporary";

/// What a message calls it: the value as it is written, `[1, 2]`, when that is short.
fn shown(text: Option<&str>) -> String {
    match text {
        Some(t) if !t.is_empty() && t.len() <= 32 && !t.contains(['\n', '\r', '`']) => t.to_owned(),
        _ => UNNAMED.to_owned(),
    }
}
