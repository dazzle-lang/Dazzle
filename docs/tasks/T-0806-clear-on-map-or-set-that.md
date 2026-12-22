---
id: T-0806
title: `clear()` on a map or set that never held anything crashes
milestone: M12
status: done
kind: bug
area: stdlib
---

From the audit of 2026-12-22, [AUD-23](../audit-2026-12-22.md#aud-23): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `hash_map.dz`, about line 203

**Done** (2026-12-22): `HashMap::clear` returns at once when the map has no slots; `HashSet`'s is the map's. It wrote the group of control bytes past the slots, which are there only once something was allocated.

`tests/run/empty_containers` calls every method that means something on an empty `List`, `HashMap`, `HashSet`, `Deque`, `BinaryHeap`, `BitSet`, `SlotMap`, `TypeMap` and `String`, once new and once after `take` left it empty. Only `clear` crashed; the rest are clean under AddressSanitizer and UBSan with clang and GCC.
