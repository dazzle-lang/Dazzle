---
id: T-1542
title: std fills and copies whole blocks, not one element at a time
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-29
---

`list.resize(n)` cleared a list of bytes one byte at a time, reading the list's address and length again after each: a byte written through a pointer could be to
either as far as C can tell. So did a `HashMap` marking its slots empty as it grows or is cleared, `fill`, and the print buffer. With the address and the count read once
before the loop, the C compiler makes it one `memset`; the print buffer and a `Deque` of plain values are copied with `memcpy`; and a `BitSet`'s `union_with`,
`intersect_with` and `difference_with` cut both sets to one length first, so nothing is checked inside the loop.

LangArena, clang, seconds before and after: `Base64::Encode` 3.17 and 1.59, `Base64::Decode` 3.03 and 2.10.

The bench suite, with T-1468 and T-1543 in it too: with clang no row is worse and `frame_systems` is 2% faster. With GCC two were marked in the first run, of 7 a side; in one of 25 `ecs_frames`
is level in time and 0.6 MiB lower in peak, where it had been 0.5 higher, and `expr` takes 1.019 of its time, inside the 3% that the same build differs by.

## Where the code is

| What | Where |
|---|---|
| Lists | `resize` in `std/collections/list.dz`, `fill` in `std/collections/extend.dz` |
| Maps | `empty_slots` in `std/collections/hash_map.dz` |
| Queues and sets | `clone` in `std/collections/deque.dz`; `std/collections/bit_set.dz` |
| Prints | `buffer` in `std/core/formatter.dz` |
| The test | `tests/run/filled_in_blocks` |
