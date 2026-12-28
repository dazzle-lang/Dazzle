//! What the type of a value that comes from two places, the arms of an `if`, may be, and what is read
//! as another type where it is, asked of every pair of types in every shape (spec §5.2, §9.1).

use dz_hir::ty::{
    assignable, is_a, join, same_clauses, FloatTy, FnKills, IntTy, MainThread, Ty, Unsafe,
};
use std::sync::Arc;

fn arc(t: &Ty) -> Arc<Ty> {
    Arc::new(t.clone())
}

fn function(view: bool, main: bool, not_safe: bool) -> Ty {
    Ty::Fn {
        params: vec![],
        ret: Arc::new(Ty::Void),
        kills: FnKills::none(),
        main_thread: MainThread(main),
        is_unsafe: Unsafe(not_safe),
        view,
    }
}

fn plain() -> Vec<Ty> {
    vec![
        Ty::Int(IntTy::I32),
        Ty::Int(IntTy::I64),
        Ty::Float(FloatTy::F32),
        Ty::IntLit,
        Ty::FloatLit,
        Ty::Str,
        Ty::ConstStr,
        Ty::CStr,
        Ty::ConstCStr,
        Ty::RawCStr,
        function(false, false, false),
        function(true, false, false),
        function(false, true, false),
        function(false, false, true),
    ]
}

fn around(t: &Ty) -> Vec<Ty> {
    vec![
        Ty::Optional(arc(t)),
        Ty::Array { len: 2, elem: arc(t) },
        Ty::Tuple(vec![t.clone(), Ty::Int(IntTy::I32)]),
        Ty::Ref { mutable: false, inner: arc(t) },
        Ty::Ref { mutable: true, inner: arc(t) },
        Ty::Ptr { mutable: false, inner: arc(t) },
        Ty::Ptr { mutable: true, inner: arc(t) },
        Ty::OwnPtr { mutable: true, inner: arc(t) },
        Ty::Slice { mutable: false, elem: arc(t) },
        Ty::Slice { mutable: true, elem: arc(t) },
        Ty::ConstSlice(arc(t)),
        Ty::Fn {
            params: vec![t.clone()],
            ret: Arc::new(Ty::Void),
            kills: FnKills::none(),
            main_thread: MainThread(false),
            is_unsafe: Unsafe(false),
            view: false,
        },
        Ty::Fn {
            params: vec![],
            ret: arc(t),
            kills: FnKills::none(),
            main_thread: MainThread(false),
            is_unsafe: Unsafe(false),
            view: false,
        },
    ]
}

fn every() -> Vec<Ty> {
    let one: Vec<Ty> = plain().iter().flat_map(around).collect();
    let two: Vec<Ty> = one.iter().flat_map(around).collect();
    [plain(), one, two].concat()
}

/// What the C of a value of it is, which is what a reference to one depends on.
fn shape(t: &Ty) -> String {
    match t {
        Ty::Str | Ty::ConstStr => "text".into(),
        Ty::CStr | Ty::ConstCStr | Ty::RawCStr => "ctext".into(),
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
            format!("^{}", shape(inner))
        }
        Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => format!("[]{}", shape(elem)),
        Ty::Optional(t) => format!("{}?", shape(t)),
        Ty::Array { len, elem } => format!("[{len}]{}", shape(elem)),
        Ty::Tuple(ts) => format!("({})", ts.iter().map(shape).collect::<Vec<_>>().join(",")),
        Ty::Fn { params, ret, view, .. } => {
            format!(
                "fn{view}({}){}",
                params.iter().map(shape).collect::<Vec<_>>().join(","),
                shape(ret)
            )
        }
        other => format!("{other:?}"),
    }
}

fn untyped(t: &Ty) -> bool {
    format!("{t:?}").contains("Lit")
}

/// Runs `ask` of every pair, with the shape of each, on a few threads, and gives what is wrong.
fn of_every_pair(ask: impl Fn((&Ty, &str), (&Ty, &str)) -> Option<String> + Sync) -> Vec<String> {
    let all: Vec<(Ty, String)> = every().into_iter().map(|t| (t.clone(), shape(&t))).collect();
    let (all, ask) = (&all, &ask);
    std::thread::scope(|scope| {
        let lanes: Vec<_> = (0..4)
            .map(|lane| {
                scope.spawn(move || {
                    let mut wrong = Vec::new();
                    for (a, x) in all.iter().skip(lane).step_by(4) {
                        wrong.extend(all.iter().filter_map(|(b, y)| ask((a, x), (b, y))));
                    }
                    wrong
                })
            })
            .collect();
        lanes.into_iter().flat_map(|l| l.join().unwrap()).collect()
    })
}

fn none_wrong(wrong: &[String]) {
    let first: Vec<_> = wrong.iter().take(20).cloned().collect();
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), first.join("\n"));
}

#[test]
fn the_type_of_two_arms_is_one_that_each_is() {
    none_wrong(&of_every_pair(|(a, _), (b, _)| match (join(a, b), join(b, a)) {
        (Some(j), Some(k)) => {
            let each = assignable(&j, a) && assignable(&j, b);
            (!each || j != k || !same_clauses(&j, &k))
                .then(|| format!("{a:?} and {b:?} are {j:?}, {k:?}"))
        }
        (None, None) => None,
        (j, k) => Some(format!("{a:?} and {b:?} are {j:?}, the other way round {k:?}")),
    }));
}

/// What a pointer or a reference refers to is not made again for it, so the two have one C type
/// (T-1509). A reference to an array makes the slice it is read as, and a pointer does not (T-1524).
#[test]
fn what_is_read_through_a_pointer_is_what_is_there() {
    none_wrong(&of_every_pair(|(want, x), (have, y)| {
        if x == y || untyped(want) || untyped(have) {
            return None;
        }
        let (to, at) = (
            |t: &Ty| Ty::Ref { mutable: false, inner: arc(t) },
            |t: &Ty| Ty::Ptr { mutable: false, inner: arc(t) },
        );
        let made = matches!((want, have), (Ty::Slice { .. }, Ty::Array { .. }));
        let wrong = is_a(want, have)
            || assignable(&at(want), &at(have))
            || assignable(&at(want), &to(have))
            || !made && assignable(&to(want), &to(have));
        wrong.then(|| format!("{have:?} read as {want:?}"))
    }));
}
