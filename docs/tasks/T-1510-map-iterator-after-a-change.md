---
id: T-1510
title: A map iterator kept over a clear reads memory given back
milestone: M12
status: done
kind: bug
area: std
filed: 2026-12-28
---

An iterator kept in a variable may be asked again after its map was cleared, grew or was replaced: that kills what the map held, not the iterator,
which refers to the map. Before T-1500 (the same day, in no release) its `get` asked whether the slot still holds an entry; T-1500 left only whether the slot is
one of the map's, on the belief that a map does not change while something walks it. That is so in a `for`, and not of a variable. A `String` read
that way was freed memory. Found by `tools/fuzz_std_views.py`, which accepted 48 bad programs where it had accepted none.

`entry_at` and `entry_at_mut` ask again whether the slot is full, once for the key and the value, where it was twice before T-1500.

## Where the code is

| What | Where |
|---|---|
| the check | `std/collections/hash_map.dz`: `entry_at`, `entry_at_mut`, `HashMapWalk` |
| the test | `a_map_iterator_reads_no_slot_without_an_entry` in `crates/dz/tests/run/emitted.rs` |
