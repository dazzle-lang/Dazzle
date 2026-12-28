---
id: T-1465
title: A heap's pop asks twice what it needs to
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-27
---

`pop` put the last element at the top and swapped it down, two comparisons a level, the second of which can seldom be guessed. It nearly always goes back to the bottom, so the hole goes all the way
down now, the larger child coming up at each level, and the element goes up from there: one comparison a level and no branch on it. `push` and `pop` hold the element out and move the others
once, where a swap moved both. This is what a pathfinder's queue does.

Pushing and popping 100,000 numbers: 8.97 ms before, 4.40 after, 4.86 in Rust. The bench suite's `astar` takes 298 ms, against 386 with 0.6.0, with the same peak (first written here as 0.64 to 0.76 of its time, one side of which was built without link-time optimisation, T-1502). Which of two equal elements comes out first was never said, and may differ. Windows, i5-13500, clang, release, the least of 7 runs with the sides taken in turn.

## Where the code is

| What | Where |
|---|---|
| the heap | `std/collections/binary_heap.dz`: `sift_up`, `sift_through` |
| the test | `tests/run/heap_orders` |
