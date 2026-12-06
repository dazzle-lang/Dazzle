---
id: T-0446
title: A tuple holding a view, as a parameter, is not followed: filter and map over a SlotMap or HashMap refused
milestone: M12
status: done
kind: bug
area: ownership
---

**Done 2026-12-06**, found by the roguelike (T-0138, "Steering by maps"). A keyed container,
`SlotMap` or `HashMap`, hands `filter` and `map` its entries as `(Key<T>, &T)` or `(&K,
&V)`, a tuple holding a view. The ties check bound a parameter as viewing what its caller
gave only when its type was a reference, a slice, a view struct, or a tuple `placed_as_view`
counts, and that last one does not count a tuple of a reference. So the closure's parameter
viewed nothing known, and both ways to reach the `&T` were refused:

```dz
let mut units = SlotMap<Unit>()
for _, &u in units.filter(fn(entry) { return entry.1.hp > 0 }) { … }
// error[DZ0436]: … tuple field provenance is not modeled yet
for _, &u in units.filter(fn(entry) {
    let (_, u) = entry
    return u.hp > 0
}) { … }
// error[DZ0436]: … tuple view destructuring is not modeled yet
```

The same for a plain function taking such a tuple. Now a parameter whose type is a tuple
that may hold a view views what it is given, as a reference parameter does, so `entry.1`
and `let (_, u) = entry` view what the caller's tuple viewed, as a tuple a call returns
already did.

## Where the code is

| What | Where |
|---|---|
| A parameter's views, bound before the body is walked | `crates/dz_flow/src/ties/body.rs`, `analyse_assuming`, the loop over `body.params` (`tuple_of_views`) |
| `t.0` and `let (a, b) = t` taking the whole's views | `body.rs`, `tuple_part` and `StmtKind::LetTuple` |
| The test: both forms over a `SlotMap` | `tests/run/iterator_adaptors/` |
