//! What the lowering asks of a type: whether it is a view, whether it owns, and what each step
//! of a path makes of one.
//!
//! A slice and a text are both a type of memory, `[]T`, and what a name of that type holds, a
//! view of it. A path tells the two apart, as `cs*` and `cs`, so beside a type goes whether it is
//! the memory: `memory` here.

use std::rc::Rc;

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::{self, Ty};

use super::ties::known::Known;
use super::{End, Step};

/// A slice or a text: a name of one holds a view, which a [`Step::Deref`] goes through.
pub(super) fn is_view(t: &Ty) -> bool {
    matches!(t, Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr)
}

/// Whether what `t` views may be written through it.
pub(super) fn views_to_write(t: &Ty) -> bool {
    matches!(t, Ty::Slice { mutable: true, .. })
}

/// A C string's reference, which is its own type and not a `&` of one.
pub(super) fn is_c_text(t: &Ty) -> bool {
    matches!(t, Ty::CStr | Ty::ConstCStr | Ty::RawCStr)
}

/// A `&` of a view is the view (`dz_c`'s `lends_view`); a `&mut` of one is a pointer to the
/// place that keeps it.
pub(super) fn lends_view(t: &Ty) -> bool {
    match t {
        Ty::Ref { mutable: false, inner } => is_view(inner) || lends_view(inner),
        _ => false,
    }
}

/// Whether `t` is a reference or a pointer to a `Trait`, held as two words.
pub(super) fn is_trait_object(table: &TypeTable, t: &Ty) -> bool {
    match t {
        Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } | Ty::Ref { inner, .. } => {
            matches!(&**inner, Ty::Named { sym, args }
                if args.is_empty() && matches!(table.get(*sym), Some(ItemSig::Trait(_))))
        }
        _ => false,
    }
}

/// A `&&T` is the `&T` it refers to (T-0449): there is one pointer, so the name it was taken of
/// may end before it does. Not a `&&Trait`, whose two words are somewhere.
pub(super) fn ref_to_ref(table: &TypeTable, t: &Ty) -> bool {
    matches!(t, Ty::Ref { mutable: false, inner }
        if matches!(**inner, Ty::Ref { .. }) && !is_trait_object(table, inner))
}

pub(super) fn is_pointer(t: &Ty) -> bool {
    matches!(t, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. })
}

/// Whether a value of `t` is dropped when it ends. [`TypeTable::needs_drop`], with a call's
/// result that may fail, whose error owns its message.
pub(super) fn owns(table: &TypeTable, t: &Ty) -> bool {
    match t {
        Ty::Fallible(_) => true,
        Ty::Array { elem: inner, .. } | Ty::Optional(inner) => owns(table, inner),
        Ty::Tuple(parts) => parts.iter().any(|p| owns(table, p)),
        // A pattern over a pack, `..List<T>`: what it repeats.
        Ty::Each(e) => owns(table, &e.ty),
        Ty::Variant(sym, index, args) => match table.get(*sym) {
            Some(ItemSig::Union { variants, .. }) => variants
                .get(*index)
                .is_some_and(|v| table.payload_types(*sym, args, v).iter().any(|t| owns(table, t))),
            _ => false,
        },
        // Asked of each name of each body, and it looks into every field.
        Ty::Named { .. } => *Known::of(table).get(t).owns.get_or_init(|| table.needs_drop(t)),
        Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy => table.needs_drop(t),
        _ => false,
    }
}

/// The parts of a `t` its drop drops one by one, in the order it does, where dropping them is all
/// it does (`dz_c`'s `Gen::drop_order`): what may be moved out of it one by one. `None` for any
/// other type, which ends whole.
pub(super) fn drop_order(table: &TypeTable, t: &Ty) -> Option<Vec<(Step, Ty)>> {
    match t {
        Ty::Tuple(parts) if parts.iter().all(|p| ty::pack_entry(p).is_none()) => {
            Some(parts.iter().enumerate().rev().map(|(i, p)| (Step::Part(i), p.clone())).collect())
        }
        Ty::Named { sym, args } => {
            let Some(ItemSig::Struct(s)) = table.get(*sym) else { return None };
            let own_drop = table.with_bases(*sym).iter().any(|b| {
                table.drop_impl(*b).is_some()
                    || table.struct_sig(*b).is_some_and(|s| {
                        s.drop.is_some() || s.cpp_owned || s.is_union || s.polymorphic
                    })
            });
            if own_drop {
                return None;
            }
            let tys = table.field_types(*sym, args, &s.fields);
            let order = s.fields.iter().zip(tys).rev();
            Some(order.map(|(f, t)| (Step::Field(f.name.as_str().into()), t)).collect())
        }
        _ => None,
    }
}

/// The type of what `step` leads to, from a `t`, and whether it is a view's memory. `Err` where
/// a `t` has no such step; [`Ty::Error`] where it has one whose type cannot be told here.
pub fn step_type(
    table: &TypeTable,
    t: &Ty,
    memory: bool,
    step: &Step,
) -> Result<(Ty, bool), &'static str> {
    // A type not yet known may have any part.
    if matches!(t, Ty::Error | Ty::IntLit | Ty::FloatLit | Ty::Never) {
        return Ok((Ty::Error, false));
    }
    if ref_to_ref(table, t) {
        let Ty::Ref { inner, .. } = t else { unreachable!() };
        return step_type(table, inner, memory, step);
    }
    let whole = |t: Ty| Ok((t, false));
    match step {
        Step::Unknown => whole(Ty::Error),
        Step::Deref => match t {
            Ty::Ref { mutable, inner } => Ok(((**inner).clone(), !mutable && is_view(inner))),
            t if is_view(t) && !memory => Ok((t.clone(), true)),
            // C's text is text: bytes, and nothing else.
            t if is_c_text(t) => Ok((Ty::Str, true)),
            _ => Err("a `*` of what is no reference"),
        },
        Step::Owned => match t {
            Ty::OwnPtr { inner, .. } => whole((**inner).clone()),
            _ => Err("a `^` of what owns no memory"),
        },
        Step::Raw => match t {
            Ty::Ptr { inner, .. } => whole((**inner).clone()),
            _ => Err("a `^?` of what is no pointer"),
        },
        Step::Element(_) => match t {
            Ty::Array { elem, .. } => whole((**elem).clone()),
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) if memory => whole((**elem).clone()),
            // `^T` may be the first of a run of them, which no type says.
            _ => whole(t.clone()),
        },
        Step::Range => match t {
            Ty::Array { elem, .. } => Ok((Ty::Slice { mutable: true, elem: elem.clone() }, true)),
            t if is_view(t) && memory => Ok((t.clone(), true)),
            _ => Ok((Ty::Slice { mutable: true, elem: t.clone().into() }, true)),
        },
        Step::Part(i) => match t {
            Ty::Tuple(parts) if parts.iter().any(|p| ty::pack_entry(p).is_some()) => {
                whole(Ty::Error)
            }
            Ty::Tuple(parts) => {
                parts.get(*i).cloned().map(|t| (t, false)).ok_or("a part a tuple has not")
            }
            _ => Err("a part of what is no tuple"),
        },
        Step::Parts(..) | Step::AnyPart => match t {
            Ty::Tuple(_) | Ty::Param(_) => whole(Ty::Error),
            _ => Err("some parts of what is no tuple"),
        },
        Step::AnyField(t) => whole((*t.0).clone()),
        Step::Field(name) | Step::Overlaid(name) => field_type(table, t, name),
        Step::Payload(index) => match t {
            Ty::Named { sym, args } => match table.get(*sym) {
                Some(ItemSig::Union { variants, .. }) => match variants.get(*index) {
                    Some(v) => match v.carries {
                        Some(c) => whole(Ty::plain(c)),
                        None => whole(Ty::Variant(*sym, *index, args.clone())),
                    },
                    None => Err("a variant a union has not"),
                },
                _ => Err("a variant of what is no union"),
            },
            _ => Err("a variant of what is no union"),
        },
        Step::Some => match t {
            Ty::Optional(inner) => whole((**inner).clone()),
            _ => Err("what a value that is no `T?` holds"),
        },
        Step::Ok => match t {
            Ty::Fallible(inner) => whole((**inner).clone()),
            _ => Err("the result of what did not fail"),
        },
        Step::Error => match t {
            Ty::Fallible(_) => whole(Ty::Error),
            _ => Err("the error of what did not fail"),
        },
    }
}

fn field_type(table: &TypeTable, t: &Ty, name: &str) -> Result<(Ty, bool), &'static str> {
    let found = match t {
        Ty::Named { sym, args } => table.struct_sig(*sym).and_then(|s| {
            let at = s.fields.iter().position(|f| f.name == name)?;
            table.field_types(*sym, args, &s.fields).into_iter().nth(at)
        }),
        Ty::Variant(sym, index, args) => match table.get(*sym) {
            Some(ItemSig::Union { variants, .. }) => variants.get(*index).and_then(|v| {
                let at = v.fields.iter().position(|f| f.name == name)?;
                table.field_types(*sym, args, &v.fields).into_iter().nth(at)
            }),
            _ => None,
        },
        Ty::Builtin(b) => b.fields().into_iter().find(|(n, _)| *n == name).map(|(_, t)| t),
        // A field every type a trait stands for has, or that a bound says.
        Ty::Param(_) | Ty::Assoc(_) | Ty::SelfTy => Some(Ty::Error),
        _ => None,
    };
    found.map(|t| (t, false)).ok_or("a field a type has not")
}

/// The step to field `index` of a `t`, a struct, a variant's payload or one of the language's
/// own.
pub(super) fn field_step(table: &TypeTable, t: &Ty, index: usize) -> Option<Step> {
    match t {
        Ty::Named { sym, .. } => {
            let s = table.struct_sig(*sym)?;
            let f = s.fields.get(index)?;
            let name = f.name.as_str().into();
            Some(if s.is_union || f.in_union { Step::Overlaid(name) } else { Step::Field(name) })
        }
        Ty::Variant(sym, variant, _) => match table.get(*sym) {
            Some(ItemSig::Union { variants, .. }) => {
                let f = variants.get(*variant)?.fields.get(index)?;
                Some(Step::Field(f.name.as_str().into()))
            }
            _ => None,
        },
        Ty::Builtin(b) => b.fields().get(index).map(|(n, _)| Step::Field((*n).into())),
        _ => None,
    }
}

/// Whether a [`Step::Parts`] is every part there is.
pub(super) fn all_parts(from: End, to: End) -> bool {
    from == End::Front(0) && to == End::Back(0)
}

/// How far down `steps`, from a value of type `t`, each is a part that ends on its own; and
/// whether what `steps` leads to is one of those, or all there is in one: what an optional
/// holds is.
pub(super) fn part_of(table: &TypeTable, t: &Ty, steps: &[Step]) -> (usize, bool) {
    if steps.is_empty() {
        return (0, true);
    }
    let known = Known::of(table);
    let mut t = known.get(t);
    for (i, step) in steps.iter().enumerate() {
        let order: &Option<Rc<[_]>> =
            t.drop_order.get_or_init(|| drop_order(table, &t.ty).map(Rc::from));
        let part = order.as_ref().and_then(|o| o.iter().find(|(s, _)| s == step));
        match part.map(|(_, of)| known.get(of)) {
            Some(of) => t = of,
            None => {
                let all = matches!(step, Step::Some | Step::Ok | Step::Error);
                return (i, all && i + 1 == steps.len());
            }
        }
    }
    (steps.len(), true)
}
