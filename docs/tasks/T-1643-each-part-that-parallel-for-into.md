---
id: T-1643
title: Each part that parallel for into gathers in a region of its own, handed over whole
milestone: M22
status: open
kind: feature
area: memory
filed: 2027-01-01
---

`parallel for &u in units into names` (T-0443, D-0289) is about five times faster than the plain loop when the passes
compute, and no faster when what they gather is mostly memory. Measured on Windows, 20 threads, one million units with a
name each, `--release`:

| What the passes do | Plain loop | `into` |
|---|---|---|
| 40 steps of arithmetic, into a sum and a maximum (clang) | 40 ms | 9 ms |
| The same (gcc) | 28 ms | 6 ms |
| Every second name cloned into a `List<String>` (clang) | 6 to 10 ms | 8 to 10 ms |
| The same (gcc) | 5 to 8 ms | 9 to 10 ms |

The ranges' parts are merged one after another on the thread that waits, which copies each list's elements (one `memcpy`
a part), and their memory comes from the shared pages. The aim is that each part has a region of its own, which the join hands
over whole, with no lock. Measure it with a loop that only allocates, beside C++ and Rust,
as the threads' memory was measured (`docs/memory.md`), and check the peak: a part's spare room is handed over with it.

| Where the code is | |
|---|---|
| What the loop is written out as | `crates/dz_check/src/check/parallel_into.rs` |
| The merge, and `std`'s implementations | `crates/dz_project/src/std/sync/merge.dz`, `collections/merge_collections.dz` |
| The regions, and what a thread's is | `std/memory`, `crates/dz_c/src/runtime/workers.c` |
