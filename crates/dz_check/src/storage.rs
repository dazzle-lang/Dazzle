//! Which values have storage of their own, and which are temporaries (T-0769).
//!
//! Two phases must agree on this. The ownership checks end a temporary with its block, so a
//! view of one kept past that is an error; the C backend gives every other value storage that
//! lasts, and a temporary storage that lasts exactly that long. A value one of them took for
//! the other's kind would be read after its storage was gone, so both ask here.

use std::collections::HashSet;
use std::sync::Arc;

use dz_hir::ty::{IntTy, Ty};
use dz_hir::{AssignOp, BlockId, Body, BodyOwner, ExprId, ExprKind, Hir, OrClause, StmtKind};
use dz_span::Span;

use dz_resolve::{Resolution, SymbolId, SymbolKind};

use crate::{ItemSig, TypeTable};

/// How deep a constant may be made of others: past any program's, and an end to a cycle the
/// checker has already reported.
const DEPTH: usize = 64;

/// The one expression a body is, as a constant's, a static's or a default's is.
pub fn single_expr(body: &Body) -> Option<ExprId> {
    let [s] = body.block(body.root).stmts.as_slice() else { return None };
    match body.stmt(*s).kind {
        StmtKind::Expr(e) => Some(e),
        _ => None,
    }
}

/// The value of the constant `e` names, in the body that declares it. `None` for anything
/// else, and for a constant of a C or C++ header, which has no body.
pub fn constant_value<'h>(hir: &'h Hir, body: &Body, e: ExprId) -> Option<(&'h Body, ExprId)> {
    let owner = match &body.expr(e).kind {
        ExprKind::Const(sym) => BodyOwner::Const(*sym),
        ExprKind::AssocConst { owner, name } => {
            BodyOwner::AssocConst { owner: *owner, name: name.clone() }
        }
        _ => return None,
    };
    let value = hir.find(&owner)?;
    Some((value, single_expr(value)?))
}

/// Whether `body` is a constant that is one object for the whole program: an array built from
/// constants alone, or any value so built that a constant or a default views
/// (`crate::lift`). A view of it never dies (spec §5.3). A constant array of anything else, a
/// call's result say, is computed at each use, and is a temporary there.
pub fn constant_object(hir: &Hir, table: &TypeTable, body: &Body) -> bool {
    if !matches!(body.owner, BodyOwner::Const(_) | BodyOwner::AssocConst { .. }) {
        return false;
    }
    let Some(e) = single_expr(body) else { return false };
    let ty = body.ty(e);
    // `const S: &[]i32 = A` is a slice of the object `A` is.
    if body.ret != Ty::Void && body.ret != *ty {
        return false;
    }
    if !matches!(ty, Ty::Array { .. }) && !crate::lift::is_lifted(&body.owner) {
        return false;
    }
    // `[]` holds nothing, whatever its elements would be (T-0438). Any other array of values
    // that own memory is built where it is used, so that each use has its own to drop.
    matches!(&body.expr(e).kind, ExprKind::ArrayLit(parts) if parts.is_empty())
        || (!table.needs_drop(ty) && of_constants(hir, table, body, e, 0))
}

/// Whether `e` is built from constants alone: computing it calls nothing the program wrote
/// and reads nothing that can change, so when and how often it is computed cannot be told.
fn of_constants(hir: &Hir, table: &TypeTable, body: &Body, e: ExprId, depth: usize) -> bool {
    if depth > DEPTH {
        return false;
    }
    let all =
        |parts: &[ExprId]| parts.iter().all(|p| of_constants(hir, table, body, *p, depth + 1));
    let default = |owner: BodyOwner| {
        hir.find(&owner)
            .and_then(|d| Some((d, single_expr(d)?)))
            .is_some_and(|(d, x)| of_constants(hir, table, d, x, depth + 1))
    };
    let ex = body.expr(e);
    match &ex.kind {
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Char(_)
        | ExprKind::Str(_)
        | ExprKind::Null
        | ExprKind::NoneOpt
        | ExprKind::EnumVariant { .. }
        | ExprKind::FnItem { .. }
        | ExprKind::MethodItem { .. }
        | ExprKind::TypeQuery { .. } => true,
        ExprKind::Const(_) | ExprKind::AssocConst { .. } => match constant_value(hir, body, e) {
            Some((b, x)) => of_constants(hir, table, b, x, depth + 1),
            // A header's constant: a number is one, and a macro of any other type may be a
            // call, or a function a loader fills in once the program runs.
            None => matches!(ex.ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char),
        },
        // A view of an object is the same whenever it is taken.
        ExprKind::Ref { mutable: false, place, .. } => {
            let mut at = *place;
            while let ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } =
                body.expr(at).kind
            {
                at = base;
            }
            constant_value(hir, body, at).is_some_and(|(b, _)| constant_object(hir, table, b))
        }
        ExprKind::Unary { operand, .. } | ExprKind::Cast { operand, .. } => all(&[*operand]),
        ExprKind::Binary { lhs, rhs, .. } => all(&[*lhs, *rhs]),
        ExprKind::ArrayLit(parts) | ExprKind::Tuple(parts) => all(parts),
        ExprKind::StructLit { ty, fields } => {
            let Some(s) = table.struct_sig(*ty) else { return false };
            fields.iter().enumerate().all(|(index, given)| match (given, s.fields.get(index)) {
                (Some(x), _) => all(&[*x]),
                (None, Some(f)) if f.has_default => {
                    // An inherited field's default is its base's, under another index.
                    f.declared_in.is_none_or(|d| d == *ty)
                        && default(BodyOwner::FieldDefault { owner: *ty, index })
                }
                (None, Some(_)) => true,
                (None, None) => false,
            })
        }
        ExprKind::UnionVariant { owner, index: variant, payload, .. } => {
            let Some(ItemSig::Union { variants, .. }) = table.get(*owner) else { return false };
            payload.iter().enumerate().all(|(index, given)| match given {
                Some(x) => all(&[*x]),
                None => match variants.get(*variant).and_then(|v| v.fields.get(index)) {
                    Some(f) if f.has_default => default(BodyOwner::PayloadDefault {
                        owner: *owner,
                        variant: *variant,
                        index,
                    }),
                    Some(_) => true,
                    None => false,
                },
            })
        }
        _ => false,
    }
}

/// Whether `ty` is a view: a reference to one refers to what it does (spec §5.2).
fn is_view(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Ref { .. }
            | Ty::Ptr { .. }
            | Ty::Slice { .. }
            | Ty::Str
            | Ty::CStr
            | Ty::Fn { view: true, .. }
    )
}

/// The temporary `place` is, or is a part of: `make()` for `make()`, `make().name` and
/// `make()[1]`. `None` where it is part of something with storage of its own, a local say, or
/// is reached through a view or a pointer.
pub fn temporary_root(hir: &Hir, table: &TypeTable, body: &Body, place: ExprId) -> Option<ExprId> {
    if is_view(body.ty(place)) {
        return None;
    }
    match body.expr(place).kind {
        ExprKind::Field { base, .. }
        | ExprKind::TupleIndex { base, .. }
        | ExprKind::Index { base, .. } => match body.ty(base) {
            Ty::OwnPtr { .. } => None,
            _ => temporary_root(hir, table, body, base),
        },
        // A constant is its value, computed where it is used, but for an array built from
        // constants alone, which is one object (T-0438, T-0769).
        ExprKind::Const(_) | ExprKind::AssocConst { .. } => {
            let object = match constant_value(hir, body, place) {
                Some((b, _)) => constant_object(hir, table, b),
                None => matches!(body.ty(place), Ty::Array { .. }),
            };
            (!object).then_some(place)
        }
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Char(_)
        | ExprKind::Null
        | ExprKind::NoneOpt
        | ExprKind::EnumVariant { .. }
        | ExprKind::UnionVariant { .. }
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
        | ExprKind::Or { .. } => Some(place),
        _ => None,
    }
}

/// Whether `t` is a trait object, a `&Trait` or a `^Trait` (spec §7.6).
pub fn is_object(res: &Resolution, t: &Ty) -> bool {
    let (Ty::Ref { inner, .. } | Ty::Ptr { inner, .. }) = t else { return false };
    matches!(&**inner, Ty::Named { sym, .. } if res.symbol(*sym).kind == SymbolKind::Trait)
        && !inner.is_own_self()
}

/// Whether `t` is a text or a slice, or may be: a `view` type parameter, or an associated type
/// declared `view`. A reference to one is, in C, the view itself, and says nothing of where that is
/// kept.
pub fn may_be_text(table: &TypeTable, t: &Ty) -> bool {
    match t.peeled_refs() {
        Ty::Str | Ty::ConstStr | Ty::Slice { .. } | Ty::ConstSlice(_) => true,
        t @ (Ty::Param(_) | Ty::Assoc(_)) => table.placed_as_view(t),
        _ => false,
    }
}

/// The view that the cast `e` makes a trait object of, where the object is of a copy of it: the
/// object keeps an address, and only a reference written where a text or a slice is kept, `&name`
/// and `&self.name`, says one. The copy lives to the end of the block, as what `&make()` refers to
/// does (spec §7.6, T-1377).
pub fn object_of_a_copy(
    table: &TypeTable,
    res: &Resolution,
    body: &Body,
    e: ExprId,
) -> Option<ExprId> {
    let ExprKind::Cast { operand, .. } = body.expr(e).kind else { return None };
    let Ty::Ref { mutable: false, inner } = body.ty(operand) else { return None };
    let of_text = is_object(res, body.ty(e)) && may_be_text(table, inner);
    (of_text && !text_is_kept(table, body, operand)).then_some(operand)
}

/// Whether `e` is a `&` of a place that holds a text or a slice, and C has its address.
fn text_is_kept(table: &TypeTable, body: &Body, e: ExprId) -> bool {
    let ExprKind::Ref { place, .. } = body.expr(e).kind else { return false };
    if matches!(body.ty(place), Ty::Ref { .. }) {
        return false;
    }
    let mut at = place;
    loop {
        match body.expr(at).kind {
            ExprKind::Static(_) => return true,
            // What a constant or a default views is one object for the whole program (T-0771).
            ExprKind::AssocConst { ref name, .. } => return crate::lift::is_lifted_name(name),
            // A method of a text is lent it as the text itself.
            ExprKind::Local(l) => {
                let local = body.local(l);
                return local.name != "self" || !may_be_text(table, &local.ty);
            }
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Index { base, .. } => match body.ty(base) {
                Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Slice { .. } => {
                    return true
                }
                _ => at = base,
            },
            ExprKind::Deref(base) => {
                return matches!(
                    body.ty(base),
                    Ty::Ref { mutable: true, .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }
                )
            }
            _ => return false,
        }
    }
}

/// Whether every value `e` may be is a place that was there before `within`, the whole
/// expression it is part of: an `if` or a `switch` that only says which array is meant. A slice
/// of one is of the array it chooses (T-0769), and of a copy, a temporary, otherwise (T-1205).
pub fn hands_on_places(hir: &Hir, table: &TypeTable, body: &Body, e: ExprId, within: Span) -> bool {
    let on = |e: ExprId| hands_on_places(hir, table, body, e, within);
    let tail = |b: BlockId| match body.block(b).stmts.last().map(|s| &body.stmt(*s).kind) {
        Some(StmtKind::Expr(e)) => on(*e),
        _ => false,
    };
    match &body.expr(e).kind {
        ExprKind::Block(b) => tail(*b),
        ExprKind::If { then, else_branch: Some(other), .. } => tail(*then) && tail(*other),
        ExprKind::Switch { arms, default, .. } => {
            arms.iter().map(|a| a.body).chain(*default).all(tail)
        }
        ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => on(*base),
        ExprKind::Index { base, .. } if matches!(body.ty(*base), Ty::Array { .. }) => on(*base),
        ExprKind::Local(l) => {
            let at = body.local(*l).span;
            at.start < within.start || at.start >= within.end
        }
        // One computed where it is named is held as a temporary (`dz_flow`'s `held`).
        ExprKind::Const(_) | ExprKind::AssocConst { .. } => {
            temporary_root(hir, table, body, e).is_none()
        }
        ExprKind::Static(_) | ExprKind::Deref(_) => true,
        _ => false,
    }
}

/// The arrays `body` gives where a slice is wanted, with no `&` written (T-0769).
///
/// `r = xs`, for an array `xs` and a slice `r`, makes `r` a view of `xs` (spec §5.3), and the
/// HIR says so only by the two types: the value is the array, and what takes it wants a slice.
/// The ownership checks give an array the place it is and no view, so without this a slice
/// made so viewed nothing, and outlived the array unseen. A call's arguments are not here: one
/// lasts as long as the call, and the checks match them with its parameters where they walk it.
pub fn arrays_viewed(body: &Body, table: &TypeTable) -> HashSet<ExprId> {
    let mut out = HashSet::new();
    let mut wanted = |e: ExprId, ty: &Ty| {
        let ty = match ty {
            Ty::Optional(inner) | Ty::Fallible(inner) => &**inner,
            ty => ty,
        };
        if matches!(ty, Ty::Slice { .. } | Ty::ConstSlice(_))
            && matches!(body.ty(e), Ty::Array { .. })
        {
            out.insert(e);
        }
    };
    // What a block hands on, as the value of `ty` it is part of.
    let tail = |b: BlockId| match body.block(b).stmts.last().map(|s| &body.stmt(*s).kind) {
        Some(StmtKind::Expr(e)) => Some(*e),
        _ => None,
    };
    // A constant's or a default's own value, where it is written as what it views.
    if crate::lift::is_value(&body.owner) {
        single_expr(body).into_iter().for_each(|e| wanted(e, &body.ret));
    }
    for s in &body.stmts {
        match &s.kind {
            StmtKind::Let { local: Some(local), init: Some(init) } => {
                wanted(*init, &body.local(*local).ty)
            }
            StmtKind::Assign { target, op: AssignOp::Assign, value, .. } => {
                wanted(*value, body.ty(*target))
            }
            _ => {}
        }
    }
    for e in &body.exprs {
        match &e.kind {
            ExprKind::Return(Some(value)) => wanted(*value, &body.ret),
            // The one builtin that takes a slice and keeps it, in the text it gives back.
            ExprKind::Builtin { name, args } if name == "str_from_utf8" => {
                let bytes = Ty::Slice { mutable: false, elem: Arc::new(Ty::Int(IntTy::U8)) };
                args.iter().for_each(|a| wanted(*a, &bytes));
            }
            ExprKind::ArrayLit(parts) => {
                if let Ty::Array { elem, .. } = &e.ty {
                    parts.iter().for_each(|p| wanted(*p, elem));
                }
            }
            ExprKind::Tuple(parts) => {
                if let Ty::Tuple(tys) = &e.ty {
                    parts.iter().zip(tys).for_each(|(p, ty)| wanted(*p, ty));
                }
            }
            ExprKind::StructLit { ty: sym, fields } => {
                if let (Some(s), Ty::Named { args, .. }) = (table.struct_sig(*sym), &e.ty) {
                    let tys = table.field_types(*sym, args, &s.fields);
                    for (f, ty) in fields.iter().zip(&tys) {
                        f.iter().for_each(|f| wanted(*f, ty));
                    }
                }
            }
            ExprKind::UnionVariant { owner, index, payload, whole: false } => {
                let (Some(ItemSig::Union { variants, .. }), Ty::Named { args, .. }) =
                    (table.get(*owner), &e.ty)
                else {
                    continue;
                };
                let Some(v) = variants.get(*index) else { continue };
                let (sym, sigs) = match v.carries.and_then(|c| Some((c, table.struct_sig(c)?))) {
                    Some((c, s)) => (c, &s.fields),
                    None => (*owner, &v.fields),
                };
                let tys = table.field_types(sym, args, sigs);
                for (f, ty) in payload.iter().zip(&tys) {
                    f.iter().for_each(|f| wanted(*f, ty));
                }
            }
            ExprKind::Block(b) => {
                tail(*b).into_iter().for_each(|t| wanted(t, &e.ty));
            }
            ExprKind::If { then, else_branch, .. } | ExprKind::IfLet { then, else_branch, .. } => {
                let ends = std::iter::once(*then).chain(*else_branch).filter_map(tail);
                ends.for_each(|t| wanted(t, &e.ty));
            }
            ExprKind::Switch { arms, default, .. } => {
                let ends = arms.iter().map(|a| a.body).chain(*default).filter_map(tail);
                ends.for_each(|t| wanted(t, &e.ty));
            }
            ExprKind::Or { clause: OrClause::Value(value), .. } => wanted(*value, &e.ty),
            ExprKind::Or { clause: OrClause::Block { body: b, .. }, .. } => {
                tail(*b).into_iter().for_each(|t| wanted(t, &e.ty));
            }
            _ => {}
        }
    }
    out
}

/// The member of an imported struct that has no address and that the place `e` is, or is inside:
/// the struct, and the member's index in it (spec §15.2). A bit-field is a few bits of another
/// member, and a member of a packed struct may sit where its type may not be. What a reference
/// or a pointer in one refers to is somewhere else, and has one.
///
/// The checker refuses what takes the address of one, and the C output writes the member itself
/// wherever it is read or assigned, never `*&member`, whose alignment C takes from its type.
pub fn without_address(table: &TypeTable, body: &Body, e: ExprId) -> Option<(SymbolId, usize)> {
    let base = match &body.expr(e).kind {
        ExprKind::Field { base, index } => {
            if let Ty::Named { sym, .. } = body.ty(*base).peeled() {
                let sig = table.struct_sig(*sym)?;
                if sig.packed || sig.fields.get(*index).is_some_and(|f| f.bitfield) {
                    return Some((*sym, *index));
                }
            }
            *base
        }
        ExprKind::Index { base, .. } => *base,
        _ => return None,
    };
    match body.ty(base) {
        Ty::Named { .. } | Ty::Array { .. } => without_address(table, body, base),
        _ => None,
    }
}
