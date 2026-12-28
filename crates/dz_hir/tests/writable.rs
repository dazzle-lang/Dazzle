//! What a writable reference may be taken for (spec §5.2, §5.3): each type is the other, in every
//! shape a value has. What is written through it is read back as what was there, so a pair that only
//! reads one way, a `const &str` as a `&str`, is no pair for a `&mut` (T-1519).

use dz_hir::ty::{assignable, IntTy, Ty};
use std::sync::Arc;

fn arc(t: &Ty) -> Arc<Ty> {
    Arc::new(t.clone())
}

fn to(mutable: bool, t: &Ty) -> Ty {
    Ty::Ref { mutable, inner: arc(t) }
}

fn pointer(mutable: bool, t: &Ty) -> Ty {
    Ty::Ptr { mutable, inner: arc(t) }
}

fn slice(mutable: bool, t: &Ty) -> Ty {
    Ty::Slice { mutable, elem: arc(t) }
}

/// `t` in every place a value has for one, and those in each other.
fn shapes(t: &Ty) -> Vec<(String, Ty)> {
    let once = |n: &str, t: &Ty| {
        vec![
            (format!("{n}?"), Ty::Optional(arc(t))),
            (format!("[2]{n}"), Ty::Array { len: 2, elem: arc(t) }),
            (format!("({n}, i32)"), Ty::Tuple(vec![t.clone(), Ty::Int(IntTy::I32)])),
            (format!("&{n}"), to(false, t)),
            (format!("&mut {n}"), to(true, t)),
            (format!("^{n}"), pointer(false, t)),
            (format!("^mut {n}"), pointer(true, t)),
            (format!("&[]{n}"), slice(false, t)),
            (format!("&mut []{n}"), slice(true, t)),
        ]
    };
    let mut out = vec![("T".to_owned(), t.clone())];
    let first = once("T", t);
    for (n, t) in &first {
        out.extend(once(&format!("({n})"), t));
    }
    out.extend(first);
    out
}

/// Each with what it reads as and is not.
fn pairs() -> Vec<(&'static str, Ty, Ty)> {
    let int = Ty::Int(IntTy::I32);
    vec![
        ("static text", Ty::ConstStr, Ty::Str),
        ("static C text", Ty::ConstCStr, Ty::CStr),
        ("a static table", Ty::ConstSlice(arc(&int)), slice(false, &int)),
        ("a writable reference", to(true, &int), to(false, &int)),
        ("a writable slice", slice(true, &int), slice(false, &int)),
        ("a value for an optional", int.clone(), Ty::Optional(arc(&int))),
    ]
}

#[test]
fn a_writable_reference_is_of_the_same_type() {
    let mut wrong = Vec::new();
    for (what, have, want) in pairs() {
        assert!(assignable(&want, &have), "{what} is read as the other");
        assert!(!assignable(&have, &want), "{what}: the other is no such thing");
        for ((shape, have), (_, want)) in shapes(&have).into_iter().zip(shapes(&want)) {
            for (kind, make) in
                [("&mut", to as fn(bool, &Ty) -> Ty), ("^mut", pointer), ("&mut []", slice)]
            {
                if assignable(&make(true, &want), &make(true, &have)) {
                    wrong.push(format!("{what}: {kind} {shape}"));
                }
                // And it is still taken for itself.
                assert!(assignable(&make(true, &have), &make(true, &have)), "{kind} {shape}");
            }
            let array = |t: &Ty| Ty::Array { len: 2, elem: arc(t) };
            for lent in [array(&have), to(true, &array(&have))] {
                if assignable(&slice(true, &want), &lent) {
                    wrong.push(format!("{what}: a `&mut []` of an array of {shape}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
