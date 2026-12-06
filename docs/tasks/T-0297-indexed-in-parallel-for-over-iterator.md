---
id: T-0297
title: indexed() in a parallel for over an iterator that skips counts rows, not places
milestone: M19
status: done
kind: design
area: concurrency
---

**Wrong against the spec.** §22.3 says a pass count from `indexed()` is the element's place
in the whole loop. A part's count starts at the part's `start`, so an iterator whose parts
hand out fewer items than `stop - start`, such as an ECS query that skips entities, gives
other numbers. Tried on 2026-11-29 with an iterator over the even numbers of a slice: a
`for` counted 0 to 5, and the `parallel for` gave 0, 5, 8, 9, 14 and 1. The counts are
still distinct, so nothing unsafe follows.

`ParallelIterate` does not say whether a part hands out every position it covers, so the
compiler cannot tell. `SliceIter` and `SliceIterMut` do.

## The ways out, for the user to decide

1. §22.3 says a count is distinct per pass, and is the element's place only over an iterator
   that hands out every position (a range, an array, a slice, a `List`).
2. `indexed()` in a `parallel for` is refused over an iterator that does not promise it, a
   second trait an iterator implements to say so.
3. `passes`' contract becomes "every part hands out exactly `stop - start` items", and a
   filtering iterator may not implement it. That rules out queries, so not this one.

## Settled (2026-12-06): option 1

The user took the spec change (r210): §22.3 now says a count is its own pass's and below
`passes()`, and is the element's place only over an iterator whose parts hand out every pass
they cover. The compiler already did this, so nothing in it changed. `ParallelIterate`'s doc
says a part may hand out fewer elements than it covers, and `tests/run/parallel_for` pins the
two promises over `Evens`, printing only what does not depend on the number of cores.

## Where the code is

| Piece | Location |
|---|---|
| The count | `parallel_for` in `crates/dz_c/src/lower.rs` ("A pass count starts where the part does") |
| The contract | `crates/dz_project/src/std/sync/parallel_iterate.dz` |
| A filtering iterator | `Evens` in `tests/run/parallel_for/src/main.dz`; `Query2` in `tests/bench_programs/ecs/libs/ecs/src/query.dz` |
