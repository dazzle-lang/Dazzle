---
id: T-1404
title: A trait's default that returns a `Self` got from a local one is not asked what its `drop` gives back
milestone: M22
status: done
kind: bug
area: ties
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker, which is being written, which refuses it; today's accepts it. `once` ends as `twice` returns, and where `Self` is a view struct with a `drop`, that runs first: "drop 1" is printed before the result is read. Written out over `W`, in no trait, it is `DZ0413`. A
`drop` that frees what the result views would leave it dangling.

```dz
trait Grown {
    fn grow(&self, by: i32) -> Self
    fn twice(&self) -> Self {
        let once = self.grow(1)
        return once.grow(2)
    }
}
view struct W {
    pub s: &i32
    pub mine: i32
    tie @s = s
}
impl Drop for W {
    fn drop(&mut self) {
        println!("drop {}", mine)
    }
}
impl Grown for W {
    fn grow(&self, by: i32) -> W in self {
        return W{ s: s, mine: by }
    }
}
fn main() {
    let mut k = 3
    let a = W{ s: &mut k, mine: 4 }
    let b = a.twice()
    println!("{}", b.s)
}
```

The new checker asks each default of a type no one knows, as it does any generic body: right for that, it is right for all, by the clauses every implementation is held to. One that is not is asked of
each type that takes it, and told at that `impl` (`crates/dz_flow/src/steps/ties/defaults.rs`, `check_impl` and `tell_impl`); only what is wrong for a type with no view and no `drop` as well is told where the
default is written. So `Grown::grown_twice` and `Flip::twice` of `tests/run` are accepted, and this is `DZ0413` at `impl Grown for W` (`tests/steps/default_wrong_for_one_type.dz`). It closes when that
checker decides in `dz check`, which has to call `check_impl` for each implementation, as no body stands for one that takes every default.

Done 2026-12-27: the second reference checker refuses it, and decides in `dz check` beside the first (T-1434). Test: `tests/errors/default_wrong_for_a_view_with_a_drop.dz`.
