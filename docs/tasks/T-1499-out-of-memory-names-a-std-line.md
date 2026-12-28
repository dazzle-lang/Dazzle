---
id: T-1499
title: A region that runs out of memory names a line of `std`
milestone: none
status: open
kind: bug
area: std
filed: 2026-12-28
---

`List<i32>(1 << 60)` in a region ends with "out of memory allocating … bytes at <std>/memory/scope_pool.dz:613", where the
heap names the line that asked, as `c_malloc` says it does. A debug build's stack has the line; a release build prints this alone.
`ScopeArena::grow`, `ScopePool::take` and the large blocks of both arenas call `c_malloc` with their own `#location`.

The line would have to be handed down the slow path of each allocation, which is measured (`tools/bench_ab.py`) before it lands.
