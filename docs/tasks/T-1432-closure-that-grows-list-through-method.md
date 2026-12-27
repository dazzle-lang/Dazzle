---
id: T-1432
title: A closure that grows a list through a method of self hides it from every caller
milestone: M22
status: done
kind: bug
area: ties
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker (T-1394), which refuses it; today's accepts it. `each_grows_quietly` says nothing of what it kills, and the closure in it calls `self.grow()`, whose clause
says `kills self.units@items`. The body of the closure is not asked for that, though `units.push(1)` written there is `DZ0438`: a kill by a method of the captured `self` is not noted. With
AddressSanitizer it ends in a heap-use-after-free, as it is and with every value on the heap.

```dz
struct World {
    pub units: List<i32>
    pub other: List<i32>

    pub fn grow(&mut self) kills self.units@items {
        units.reserve(1000)
    }

    pub fn each_grows_quietly(&mut self) {
        each(&other, fn(u) { self.grow() })
    }
}
fn each(xs: &List<i32>, f: view fn(i32)) {
    for x in xs {
        f(x)
    }
}
fn main() {
    let mut w = World{ units: List<i32>(), other: List<i32>() }
    w.units.push(7)
    w.other.push(7)
    let first = &w.units[0]
    w.each_grows_quietly()
    println!("{}", first)
}
```

The new checker closes it, and says the words that a closure needs: `DZ0438` for what it captured, `DZ0568` for a static and for its own parameters, never `DZ0415`, for it has no clause to write
(`Walk::allowed`, `crates/dz_flow/src/steps/ties/own.rs`; `tests/steps/closure_ends_what_it_captured.dz`). Once it decides beside today's, `tests/errors/retain_closure_reaches_its_collection.dz` has one
`DZ0438` more, at line 40, where a closure calls `self.grow()`.

Done 2026-12-27: the second reference checker refuses it, and decides in `dz check` beside the first (T-1434). Test: `tests/errors/closure_grows_a_list_of_self.dz`.
