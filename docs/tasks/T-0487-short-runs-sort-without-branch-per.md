---
id: T-0487
title: Short runs of a sort without a branch per element
milestone: M22
status: done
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

## Done (2026-12-09)

Short runs of elements that move as bytes and are at most 32 bytes are sorted by a sorting
network for their length (`network_sort`), every other element type still by insertion
sort. One table, `LIST_NETWORK`, holds a network for each length from 2 to 16: Batcher's
odd-even merge sort for the next power of two, less every pair reaching past the length
(those inputs act as larger than all, so the pair never swaps). Lengths 2 to 8 have the
fewest pairs known, and 9 to 16 three or four more. Each was checked by the 0-1 principle
when generated, and `tests/run/sorting` checks the table as built.

**What made the swap branchless.** Each compiler turns a different spelling back into a
branch. clang branched on `if` and on an offset times the comparison (`(j - i) * swaps`),
GCC on a select of the two values or of two pointers, and both on 16-byte structs. Indexing
a two-element array of the positions by the comparison (`at[swaps]`, `at[1 - swaps]`) is
branchless in both, for numbers and for structs.

**What else it took.** The array is read into a local before the loop, in `network_sort`
and in `partition_branchless`: the C is built with `-fno-strict-aliasing`, so each store of
an element made the compiler read `m_data` again, four times per two elements in the
partition. That alone took the sort benchmark from 827 to 695 ms with clang.

Measured on Linux (Ryzen 7 H 255), 300 sorts of 85,000 random `u32`s and of 85,000 `u64`s:

| Build | Time | Instructions | Branch misses |
|---|---:|---:|---:|
| before, clang | 990 ms | 12.7 billion | 68.8 million |
| after, clang | 695 ms | 12.9 billion | 22.3 million |
| before, GCC | 957 ms | 13.6 billion | 60.7 million |
| after, GCC | 654 ms | 12.9 billion | 19.8 million |
| Rust, `sort_unstable` | 472 ms | 8.3 billion | 22.5 million |

Branch misses are now Rust's. What is left of the gap is instructions: about 24 to a pair
of the network, from the table, its bounds checks and the pair of positions on the stack,
where Rust's networks are written out for two lengths and merge the rest. Runs of 8 or 12
in place of 16 were slower. `frame_systems`, 5 runs each: 3.62 s to 3.11 s with clang and
3.64 to 3.12 with GCC, against Rust's 3.20; its median frame 2,734 µs to 2,262 (Rust's
2,277), and its 99th percentile 21.4 ms to 19.3 (Rust's 20.5).

Not measured: MSVC, which neither spelling was tried on.

## Where the code is

| What | Where |
|---|---|
| The sort | `crates/dz_project/src/std/collections/list.dz` (`introsort`, `network_sort`, `insertion_sort`, `partition_branchless`, `LIST_INSERTION_RUN`) |
| The networks | `list.dz` (`LIST_NETWORK`, `LIST_NETWORK_AT`); made and checked by `tools/sort_networks.py` |
| The test | `tests/run/sorting` (`networks`) |
| The orders | `crates/dz_project/src/std/collections/sort.dz` |
| Rust's, to read | `library/core/src/slice/sort/shared/smallsort.rs` in the Rust sources |
