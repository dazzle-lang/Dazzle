---
id: T-0440
title: A consuming for that breaks never drops the elements it did not reach
milestone: M15
status: done
kind: bug
area: codegen
---

Found 2026-12-06 building T-0011's consuming `parallel for`. `for c in crates`, over an array
the function owns of values that are not plain, takes each element out as its pass begins
(§10.4, D-0106). The lowering means the array's own drop after the loop to drop what a
`break` left, as its comment says, and every value is dropped once (§6.5). It is not: the C copies the array out of `crates` into a temporary and resets `crates`, the
passes take from the copy, and only `crates`, empty, is dropped. The copy is never dropped,
so after a `break` (or a `return` from the body) the elements not reached are never dropped:
their `drop` does not run and what they own leaks.

```dz
let crates = made()           // four crates, ids 1 to 4, a `drop` that prints its id
for c in crates {
    if c.id == 2 {
        break
    }
}
// prints "drop 1", "drop 2"; 3 and 4 are never dropped
```

A `parallel for` cannot stop early (DZ0431), so it takes every element and is not affected.

| What | Where the code is |
|---|---|
| The sequential loop over an array, and its `Pass` | `for_stmt`'s array arm, `crates/dz_c/src/lower.rs` (`Pass { item: at, …, owned: consuming, moved: consuming }`) |
| A pass's element taken and its slot reset | `bind_element`, `crates/dz_c/src/lower.rs` |
| The subject's temporaries kept for the loop's scope | `keep_subject_temps`, `crates/dz_c/src/lower.rs` |

**Done 2026-12-06.** The copy the loop takes is dropped by the scope around the loop; the
passes have reset every slot they took, so it drops only what a `break` or a `return` left,
each once. `until` and `found` in `tests/run/loops` print every drop.
