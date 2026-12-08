---
id: T-0487
title: Short runs of a sort without a branch per element
milestone: M22
status: open
kind: feature
area: std
---

After T-0486, `List::sort` of 85,000 random `u32`s, 300 times, takes 485 ms (clang) and 475
(GCC), where Rust's `sort_unstable` takes 241. The partition no longer mispredicts; what
does is the insertion sort of each run of 16 or fewer, whose inner loop ends at an
unpredictable place: 30 million branch misses in that run against Rust's 10.7 million, about
1.2 an element against 0.4, and 7.0 billion instructions against 4.3. A shorter or longer
run (8, 24) changes nothing measurable.

Rust sorts short runs of small types with sorting networks, conditional swaps that select
rather than branch (`core::slice::sort::shared::smallsort`, `small_sort_network`), and
merges sorted halves branchlessly. To do:

- For elements that move as bytes and are small (`T::is_relocatable`,
  `LIST_BRANCHLESS_SIZE`), sort a short run without a branch on the comparison: a
  conditional swap whose two indices are selected (so a C compiler emits `cmov`), applied
  as a sorting network for the run's length, or sort4/sort8 networks and a branchless merge
  as Rust's. Measure in instructions and branch misses as well as time, with clang and
  GCC.
- Keep insertion sort for other elements.
- Check with every length 0 to a few hundred, sorted, reversed, equal and few-distinct
  inputs, as the session's `sortcheck` did (all orders and lengths, and that the elements
  are a permutation of the input), and add it as a `tests/run` program.
- Record a suite run after (`tools/bench_programs.py --record`): `frame_systems` sorts
  85,000 keys a frame and 150,000 to 400,000 on spikes.

## Where the code is

| What | Where |
|---|---|
| The sort | `crates/dz_project/src/std/collections/list.dz` (`introsort`, `insertion_sort`, `LIST_INSERTION_RUN`) |
| The orders | `crates/dz_project/src/std/collections/sort.dz` |
| Rust's, to read | `library/core/src/slice/sort/shared/smallsort.rs` in the Rust sources |
