//! Walking into what a type holds, for a question whose answer is what its parts answer (T-1086).

use crate::Ty;

/// The named types a question has met, in order: those it is being asked inside of, and those
/// already found to have nothing against it.
///
/// Whole types, arguments and all: `Pair<Pair<String>>` holds a `Pair<String>`, which is another
/// type with an answer of its own. Told apart by their declarations alone, the inner one was
/// taken for the outer met again, and a `List<List<Rc<i32>>>` was `Send`.
#[derive(Clone, Default, Debug)]
pub(crate) struct Walk {
    met: Vec<Ty>,
    endless: bool,
}

/// What [`Walk::enter`] says of a type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Step {
    /// Look inside it, then [`Walk::leave`] it.
    Inside,
    /// It was met before, further out, `struct Tree { kids: List<Tree> }`, or beside this: it
    /// says nothing new. Each is looked into once, since types that hold one another, a syntax
    /// tree's, are reached by more ways than can be followed.
    Met,
    /// Something here holds itself with an ever larger argument, so the walk has no end. No
    /// instance of it can be made (spec §8.4, `DZ0536`).
    Endless,
}

impl Walk {
    pub(crate) fn enter(&mut self, ty: &Ty) -> Step {
        if self.met.contains(ty) {
            return Step::Met;
        }
        self.endless |= matches!(ty, Ty::Named { args, .. } if endless(args.iter()));
        if self.endless {
            return Step::Endless;
        }
        self.met.push(ty.clone());
        Step::Inside
    }

    /// Done with `ty`, which `enter` said to look inside. With something against it, what was
    /// met from there on is forgotten: it may have counted on the answer being another.
    pub(crate) fn leave(&mut self, ty: &Ty, nothing_against: bool) {
        if !nothing_against {
            let at = self.met.iter().position(|t| t == ty).unwrap_or(0);
            self.met.truncate(at);
        }
    }

    /// Whether a question is being asked at all.
    pub(crate) fn is_empty(&self) -> bool {
        self.met.is_empty()
    }
}

/// How deeply type arguments may nest before instantiation is taken not to terminate.
///
/// `Buffer<Buffer<f32>>` is depth 2, and real programs stay in single digits. The bound is
/// the compiler's rather than C++'s template depth, so the error names Dazzle code and the
/// line that caused it (spec §8.4).
pub const MAX_DEPTH: usize = 32;

/// How many types one instantiation's arguments may be made of, for the same reason: `f<T>` that
/// calls `f<Pair<T, T>>` doubles them at each step, two thousand million at the depth above, and
/// a pack that grows by one at each call never nests at all (T-0844).
pub const MAX_PARTS: usize = 512;

/// Takes the types `t` is made of from `left`: false once there are more.
fn fits(t: &Ty, left: &mut usize) -> bool {
    if *left == 0 {
        return false;
    }
    *left -= 1;
    match t {
        Ty::Named { args, .. } => args.iter().all(|a| fits(a, left)),
        Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => fits(i, left),
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
            fits(inner, left)
        }
        Ty::Array { elem, .. } | Ty::Slice { elem, .. } => fits(elem, left),
        Ty::Tuple(parts) => parts.iter().all(|a| fits(a, left)),
        Ty::Fn { params, ret, .. } => params.iter().chain([&**ret]).all(|a| fits(a, left)),
        _ => true,
    }
}

/// Whether an instance of `args` is one of a chain that has no end: more deeply nested, or of
/// more types, than any program's.
pub fn endless<'a>(args: impl Iterator<Item = &'a Ty>) -> bool {
    let mut left = MAX_PARTS;
    let mut deep = 0;
    for t in args {
        // Counted first, and no further than the bound: only then is a walk of it all cheap.
        if !fits(t, &mut left) {
            return true;
        }
        deep = deep.max(depth(t));
    }
    deep >= MAX_DEPTH
}

/// How deeply type arguments nest: `f32` is 0, `Buffer<f32>` 1, `Buffer<Buffer<f32>>` 2.
///
/// Every type built from another counts a level, not only a generic one: `fn nest<T>(x: T)`
/// calling `nest([x])` instantiates at `[1]T`, `[1][1]T`, … and never names a generic type
/// at all. Counting only `Named` let that run until the compiler's own stack overflowed.
fn depth(t: &Ty) -> usize {
    match t {
        Ty::Named { args, .. } => 1 + args.iter().map(depth).max().unwrap_or(0),
        Ty::Optional(i) | Ty::Fallible(i) | Ty::Range(i) => 1 + depth(i),
        Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
            1 + depth(inner)
        }
        Ty::Array { elem, .. } | Ty::Slice { elem, .. } => 1 + depth(elem),
        Ty::Tuple(parts) => 1 + parts.iter().map(depth).max().unwrap_or(0),
        Ty::Fn { params, ret, .. } => {
            1 + params.iter().chain([&**ret]).map(depth).max().unwrap_or(0)
        }
        _ => 0,
    }
}
