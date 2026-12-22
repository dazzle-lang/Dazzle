---
id: T-0788
title: A huge or negative count makes containers overlap other memory
milestone: M12
status: open
kind: bug
area: stdlib
---

From the audit of 2026-12-22, [AUD-05](../audit-2026-12-22.md#aud-05): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `list.dz`, about line 129
- `deque.dz`, about line 98
- `string.dz`, about line 408
- `hash_map.dz`, about line 392
- `string_32.dz`
- `heap.dz`
- `scope_arena.dz`
- `scope_pool.dz`
- `shared_arena.dz`
