---
id: T-1383
title: A field read through a reference in a tuple, in a closure, is refused as not followed
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. `DZ0436`, "tuple field provenance is not modeled yet", at `a.1`: sorting a list of `(score, &Player)`. T-0446 and T-1325 are the same words for other shapes, and are done.

```dz
struct Player {
    pub goals: i32
}

fn main() {
    let x = Player{ goals: 1 }
    let y = Player{ goals: 2 }
    let mut all = List<(i32, &Player)>()
    all.push((1, &x))
    all.push((2, &y))
    all.sort_by(fn(a, b) { return a.1.goals > b.1.goals })
    println!("{}", all[0].1.goals)
}
```

Done 2026-12-27: the first check still cannot follow it, and there the second decides (T-1434). Test: `tests/flow/field_through_a_reference_in_a_tuple.dz`.
