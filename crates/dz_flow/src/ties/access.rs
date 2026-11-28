//! What a view passed by value to a parallel call can do to one type's part (spec §22.8):
//! read off the `&` and `&mut` it holds, which bound what safe code can do with it.

use dz_check::{ties, ItemSig, TypeTable};
use dz_hir::ty::Ty;
use dz_resolve::Resolution;

use super::{keyed_element, Index, Place, Step};

/// Whether `place` is in one type's part that a value of type `view` cannot write: nothing
/// it holds reaches into that type mutably, nor reaches something that holds it. Anything
/// this cannot follow counts as able to.
pub(super) fn reads_part(table: &TypeTable, res: &Resolution, view: &Ty, place: &Place) -> bool {
    let Some(key) = place.steps.iter().find_map(|step| match step {
        Step::Element(Index::Type(key)) | Step::Part(Index::Type(key)) => Some(*key),
        _ => None,
    }) else {
        return false;
    };
    if view.has_params() {
        return false;
    }
    let mut held = Vec::new();
    reached(table, res, view, &mut held, &mut Vec::new());
    // The type the part was kept for, among those the view refers to.
    let named = |t: &Ty| keyed_element(&ties::Key(t.clone())) == Step::Element(Index::Type(key));
    let Some((part, _)) = held.iter().find(|(t, _)| named(t)) else { return false };
    held.iter().filter(|(_, mutable)| *mutable).all(|(t, _)| {
        !may_hold(table, res, part, t, &mut Vec::new())
            && !may_hold(table, res, t, part, &mut Vec::new())
    })
}

/// Every type a value of `t` refers to, and whether mutably. What is behind a `&` is not
/// followed, since nothing reachable through one is written (spec §5.2). Nor is a `std`
/// type's raw pointer, its own business: what safe code writes through a container is its
/// elements, which writing the container already says.
fn reached(
    table: &TypeTable,
    res: &Resolution,
    t: &Ty,
    out: &mut Vec<(Ty, bool)>,
    seen: &mut Vec<Ty>,
) {
    match t {
        Ty::Ref { mutable, inner } | Ty::Ptr { mutable, inner } => {
            out.push(((**inner).clone(), *mutable));
            if *mutable {
                reached(table, res, inner, out, seen);
            }
        }
        Ty::Slice { mutable, elem } => {
            out.push(((**elem).clone(), *mutable));
            if *mutable {
                reached(table, res, elem, out, seen);
            }
        }
        Ty::ConstSlice(elem) => out.push(((**elem).clone(), false)),
        Ty::OwnPtr { inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) => {
            reached(table, res, inner, out, seen);
        }
        Ty::Array { elem, .. } => reached(table, res, elem, out, seen),
        Ty::Tuple(parts) => parts.iter().for_each(|p| reached(table, res, p, out, seen)),
        Ty::Named { sym, args } => {
            if seen.contains(t) {
                return;
            }
            seen.push(t.clone());
            let std = res.symbol(*sym).module == res.prelude;
            for part in members(table, *sym, args) {
                if !(std && matches!(part, Ty::Ptr { .. })) {
                    reached(table, res, &part, out, seen);
                }
            }
        }
        _ => {}
    }
}

/// What a value of the struct or union `sym` at `args` is made of.
fn members(table: &TypeTable, sym: dz_resolve::SymbolId, args: &[Ty]) -> Vec<Ty> {
    let mut out = Vec::new();
    match table.get(sym) {
        Some(ItemSig::Struct(_)) => {
            for owner in table.with_bases(sym) {
                let Some(s) = table.struct_sig(owner) else { continue };
                let own_args = table.args_as(sym, args, owner);
                out.extend(table.field_types(owner, &own_args, &s.fields));
            }
        }
        Some(ItemSig::Union { variants, .. }) => {
            for v in variants {
                out.extend(table.payload_types(sym, args, v));
            }
        }
        _ => {}
    }
    out.iter().map(|t| table.normalize(t)).collect()
}

/// Whether a value of `inner` may be part of a value of `outer`: it is one, holds one by
/// value or as an element, or erases what it holds, which may then be any type.
fn may_hold(
    table: &TypeTable,
    res: &Resolution,
    outer: &Ty,
    inner: &Ty,
    seen: &mut Vec<Ty>,
) -> bool {
    if outer == inner || outer.has_params() || inner.has_params() {
        return true;
    }
    let mut holds = |t: &Ty| may_hold(table, res, t, inner, seen);
    match outer {
        Ty::Ref { inner: i, .. } | Ty::OwnPtr { inner: i, .. } => holds(i),
        // Anyone's memory, which `unsafe` code may hand out as any part of this value.
        Ty::Ptr { .. } => true,
        Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => holds(i),
        Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => holds(elem),
        Ty::Tuple(parts) => parts.iter().any(holds),
        Ty::Named { sym, args } => {
            if seen.contains(outer) {
                return false;
            }
            seen.push(outer.clone());
            // A trait's value, a `TypeMap`, a base with `virtual` methods, which may be any
            // struct inheriting it, or an opaque C or C++ type may hold anything.
            match table.get(*sym) {
                Some(ItemSig::Trait(_)) => return true,
                Some(ItemSig::Struct(s))
                    if s.keyed_tie.is_some() || s.polymorphic || s.opaque || s.cpp_owned =>
                {
                    return true;
                }
                _ => {}
            }
            // `std`'s containers keep their elements behind raw pointers of their own, and
            // an allocator, which holds none of them.
            let std = res.symbol(*sym).module == res.prelude;
            args.iter().any(|a| may_hold(table, res, a, inner, seen))
                || members(table, *sym, args).iter().any(|m| match m {
                    Ty::Ptr { inner: pointee, .. } if std => {
                        !pointee
                            .named()
                            .is_some_and(|t| matches!(table.get(t), Some(ItemSig::Trait(_))))
                            && may_hold(table, res, pointee, inner, seen)
                    }
                    other => may_hold(table, res, other, inner, seen),
                })
        }
        _ => false,
    }
}
