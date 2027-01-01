---
id: T-1630
title: Checking a for over a Filter in a generic function takes forty seconds
milestone: none
status: done
kind: bug
area: flow
filed: 2027-01-01
---

`dz check` of this took 20 s with a debug build of `dz`, and 7 s with a release build older than T-1385:

```dz
fn long_ones<view C: Iterable>(xs: &C, keep: view fn(C::Iter::Item) -> bool) -> i32 {
    let mut n = 0
    for _ in xs.filter(keep) { n += 1 }
    return n
}
```

T-1385's `tests/run/chained_adaptors` has two such functions, so a check of it took 42 s, and `tools/fuzz_mutate.py`, which allows a check 10 s, failed
at each seed that picked that program (seed 266 among CI's).

At a call, the reference checker asks what each view under a lent value may be left pointing at (`walked_down`). It followed every view held in every slot from
each slot, and the slots of a chain hold the same views: of 60,083 views gathered by one search 21 were different. Two searches for one slot also went
over the same places again. Now a view is followed once for each slot, the searches for one slot share the places they have been to, and what is found is
kept once. No answer changed: every snapshot and every program of `tests/errors` is as it was.

| `dz check`, debug build | before | now |
|---|---|---|
| the function above | 19.5 s | 1.0 s |
| `tests/run/chained_adaptors` | 42 s | 1.1 s |
| `tests/run/hello`, for scale | | 0.7 s |

Three adaptors in a row are still slow, for another reason: T-1631.

Test: `a_chain_in_a_generic_function_is_checked_soon` (`dz_flow/tests/steps.rs`).

| What | Where |
|---|---|
| what a callee may leave where | `walked_down`, `crates/dz_flow/src/steps/ties/calls.rs` |
| one search, and what searches share | `views_from`, `Done`, `crates/dz_flow/src/steps/ties/clauses.rs` |
