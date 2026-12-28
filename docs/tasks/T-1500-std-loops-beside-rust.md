---
id: T-1500
title: Reversing a list, retaining in one and walking a map are slower than in Rust
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-28
---

Found by timing `std` beside Rust, one operation at a time.

- **`List::reverse`** swapped one pair a turn, and the C compiler could not do several at once, since a write may be to what the next
  pair reads. It reads four from each end before it writes any now.
- **`List::retain`** branched on each answer, which on numbers of no order is guessed wrong half of the time. Elements that are
  trivially copyable and no larger than `LIST_BRANCHLESS_SIZE` are copied down whether they stay or not.
- **`HashMap`'s iterators** asked twice whether the slot is one of the map's and whether it is full, for the key and for the value. They ask once
  whether the slot is past the last. `get` of an iterator that is not `valid` says so. (That was too little: T-1510.)

| | Before | After | Rust |
|---|---|---|---|
| `retain` | 2.70 ms | 0.35 | 2.14 |
| `reverse` | 1.16 | 0.65 | 0.36 |
| walking a map | 1.57 | 1.44 | 1.40 |

Windows, i5-13500, clang, release, the least of 5 runs.

`tools/bench_ab.py` on Windows: nothing is slower. It marks `ecs_frames` for 0.5 MiB more, and that is chance: its C differs in line numbers and a
message alone, and its peak is 13.8, 14.4 or 14.8 MiB from run to run with either compiler (24 runs each). Not measured on Linux.

What was tried and gave nothing worth its lines: `join` working out its length first, `SlotMap` without its second bounds check (4%),
`#[inline]` on `retain` (2%).

## Where the code is

| What | Where |
|---|---|
| the lists | `std/collections/list.dz`: `retain`, `reverse` |
| the maps | `std/collections/hash_map.dz`: `entry_at`, `entry_at_mut` |
| the tests | `tests/run/list_changed_in_place`; `a_map_iterator_reads_no_slot_without_an_entry` in `crates/dz/tests/run/emitted.rs` |
