---
id: T-0448
title: A named function passed to filter or map is refused as not followed (DZ0436)
milestone: M12
status: open
kind: bug
area: ownership
---

Found by the roguelike (T-0138, "Steering by maps"), 2026-12-06. §7.8 says a plain function
converts to a `view fn` of its signature, and `sort_by(before)` takes one so. But handed to
`filter` or `map`, whose result is `in (self, keep)`, a function's name is refused twice:

```dz
struct Unit {
    pub hp: i32 = 0
}

fn standing(u: &Unit) -> bool {
    return u.hp > 0
}

fn main() {
    let list = List<Unit>()
    let mut n = 0
    for &u in list.filter(standing) {
        n += u.hp
    }
    println!("{}", n)
}
```

```
error[DZ0436]: the ownership check cannot follow this: tuple iterator bindings are not modeled yet
error[DZ0436]: the ownership check cannot follow this: a returned view has no unambiguous input tie
```

A closure, `list.filter(fn(u) { return standing(u) })`, is accepted, so the game wraps its
functions so. Two things are wrong: the converted function views nothing, so the result's
`in (self, keep)` should be `self`'s alone, not ambiguous; and the first message names a
tuple binding where the loop binds `&u`, no tuple.

## Where the code is

| What | Where |
|---|---|
| "a returned view has no unambiguous input tie" | `crates/dz_flow/src/ties/body.rs`, `invoke`, the `ReturnTie::Unknown` arm: the converted function gave the result no tie it could name |
| "tuple iterator bindings are not modeled yet" | `body.rs`, `stmt`, the `for` loop's bindings over an iterator whose value is unknown |
| `filter` and `map`, `in (self, keep)` | `crates/dz_project/src/std/core/iterate.dz` |
| Where a closure is accepted, the model to follow | `tests/run/iterator_adaptors/` |
