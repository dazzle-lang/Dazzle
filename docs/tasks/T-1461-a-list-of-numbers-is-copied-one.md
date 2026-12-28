---
id: T-1461
title: A list of plain values is copied one at a time
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-27
---

`xs.clone()` built each element with its own `clone()`, which the C compiler does not turn into one copy. A list whose elements are plain, `T::is_trivially_copyable`, is copied with one
`memcpy` now, as `extend` did. A type with a `Clone` of its own is not trivially copyable, so its `clone` is called as before.

50 copies of a list of 100,000 numbers: 1.20 ms before, 0.39 after, 0.38 in Rust. Windows, i5-13500, clang, release, the least of 7 runs with the sides taken in turn.

Tried and left out: `==` of lists 32 elements at a time (3 times as fast) asks a type's own `eq` about elements past the first that differs, which a program can see; `reverse` with no
bounds checks gained nothing (Rust's is 4 times as fast, with vectors).

## Where the code is

| What | Where |
|---|---|
| the copy | `std/collections/list.dz`: `Clone for List` |
| the test | `tests/run/list_shifts` |
