---
id: T-0486
title: "List's sort: comparisons inlined, branchless partition"
milestone: M22
status: done
kind: feature
area: std
---

`frame_systems`, given its C++ and Rust halves (T-0485), took 8.3 s with clang and 6.5 s
with GCC, against C++'s 6.6 s and Rust's 3.2 s. Its profile was the sort: 74% of the run
with clang, 63% with GCC, against 23% of Rust's. Measured alone, 300 sorts of 85,000 random
`u32`s took 1,640 ms (clang) and 1,020 ms (GCC); C++'s `std::sort` 975 ms; Rust's
`sort_unstable` 241 ms. Two causes:

- **The comparison was a function value.** `sort()` called `sort_by(ord_before<T>)`, and
  the function was passed down the recursion. GCC clones the sort for the constant and
  inlines it; clang calls it through the pointer on every comparison.
- **Hoare's partition mispredicts.** Its scans branch on every comparison, which on random
  keys is a coin's toss, about one misprediction an element. Rust's partition has no
  branch on the comparison.

Done:

- The sort is generic over the order it sorts by, `SortOrder<T>` (`std/collections/
  sort.dz`): `sort()` passes `ByOrd<T>`, whose `before` is `cmp` in place, and `sort_by`
  passes `ByFunction<T>`, which calls the function. `List::sort_in` is the sort. The
  function is handed to every `before` as a parameter rather than kept in a field of
  `ByFunction`: `#[no_heap]` follows a function value through parameters but not fields,
  and with a field it could no longer see what `sort` calls (a `#[no_heap]` run test
  sorting refused with `DZ0437`). `sort()` passes `ord_before<T>`, which `ByOrd` ignores.
- That needed a checker fix: a method's own type parameter bounded by a trait naming the
  struct's parameter (`fn sort_in<O: SortOrder<T>>` on `List<T>`) was checked with `T` left
  as it was, so no impl matched, even on a `List<u32>`. `instantiate_sig` now fills the
  struct's arguments into the method's bounds, and `check_bounds` substitutes every
  parameter the call solved. `tests/workspace/typed/src/method_bounds.dz` and a case at the
  end of `typeerrors/src/errors.dz` hold it.
- Elements that move as bytes (`T::is_relocatable`) and are at most 32 bytes are split by a
  branchless cyclic Lomuto partition, as Rust's: the pivot held in a local, each element
  moved to the end of the left side, which grows when it belongs there. A range whose
  pivot equals the pivot before it puts every equal element left in one pass (pdqsort's),
  so many equal keys cost a pass each, not quadratic time. Larger or non-relocatable
  elements keep Hoare's partition.

Measured (the sort alone, same machine): 485 ms with clang and 475 with GCC, twice as fast
as `std::sort`, half as fast as Rust's. `frame_systems`: 3.61 s with clang (from 8.28) and
4.72 s with GCC (from 6.49): 0.55 of C++'s time with clang, 1.13 of Rust's. What is left of
the sort's gap is its short runs, insertion sorted with a misprediction an element: T-0487.

Writing `ByFunction` found T-0488: when it held the function, its field was first named `before`, like the trait's
method, and `(self.before)(a, b)` called the method, recursing until the stack overflowed,
where the checker should have refused the pair (`DZ0585`).

## Where the code is

| What | Where |
|---|---|
| The sort | `crates/dz_project/src/std/collections/list.dz` (`sort_in`, `introsort`, `partition_branchless`, `median_to`) |
| The orders | `crates/dz_project/src/std/collections/sort.dz` (`SortOrder`, `ByOrd`, `ByFunction`) |
| The bound fix | `crates/dz_check/src/lib.rs` (`instantiate_sig`), `crates/dz_check/src/check.rs` (`check_bounds`), `check/packs.rs` |
| The benchmark | `tests/bench_programs/frame_systems` |
