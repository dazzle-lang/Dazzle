---
id: T-1462
title: A walk over a map looks at every slot by itself
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-27
---

`for k, v in map` asked each slot's control byte whether it held an entry, a branch that cannot be guessed. The iterators keep a group's answer now, eight slots at a time and a bit each
(`HashMapWalk`), and go from one bit to the next, as Rust's do. A map cannot gain or lose an entry while something walks it (spec §6.7), so what is kept stays true.

Walking a map of 20,000 numbers 50 times: 5.61 ms before, 1.92 after, 1.73 in Rust. A first try found the next group with an entry from the slot each time, and gained nothing: each step waited
for the one before. Windows, i5-13500, clang, release, the least of 7 runs with the sides taken in turn.

## Where the code is

| What | Where |
|---|---|
| the walk | `std/collections/hash_map.dz`: `HashMapWalk`, `full_in_group`; the five iterators beside it |
| the test | `tests/run/map_walks` |
