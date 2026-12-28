---
id: T-1468
title: sort_by calls its function through a pointer for every comparison
milestone: M12
status: open
kind: feature
area: std
filed: 2026-12-27
---

`xs.sort_by(fn(a, b) { return a.depth < b.depth })` takes 1.12 to 1.28 times Rust's `sort_unstable_by` (200,000 structs of 8 bytes: 15.5 ms against 12.8), and 0.78 of C's `qsort`. `sort()` of numbers, which compares in place, is at
1.03. `sort_by` takes a `view fn`, one function for every closure, so the comparison is a call through a pointer that clang does not see through the recursion (T-0486); Rust makes the sort again for each closure.

Ways to look at: a sort made for each function given, as `sort_in` is for an order, which the monomorphization would have to do for a closure written in the call (no change to the language, more C for each call); or
`sort_by_key(fn(x) { return x.depth })`, which compares the keys in place and calls its function once an element where the keys are kept. The second is new in `std`, for the owner to decide.

## Where the code is

| What | Where |
|---|---|
| the call | `std/collections/sort.dz`: `ByFunction`; `std/collections/list.dz`: `sort_by`, `sort_in` |
