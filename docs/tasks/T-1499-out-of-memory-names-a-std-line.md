---
id: T-1499
title: A region that runs out of memory names a line of `std`
milestone: none
status: done
kind: bug
area: std
filed: 2026-12-28
---

`List<i32>(1 << 60)` in a region ends with "out of memory allocating … bytes at <std>/memory/scope_pool.dz:613", where the
heap names the line that asked, as `c_malloc` says it does. A debug build's stack has the line; a release build prints this alone.
`ScopeArena::grow`, `ScopePool::take` and the large blocks of both arenas call `c_malloc` with their own `#location`.

The line would have to be handed down the slow path of each allocation, which is measured (`tools/bench_ab.py`) before it lands.

## Done 2026-12-28

`grow`, `alloc_slow` and the rest take the line their caller was given, and hand it to `c_malloc`. The pointer bump, which is what is inlined, is as
it was.

`bench_ab` on Windows with clang: 0.98x to 1.02x in time over 7 runs, and the four rows past 2% (`frame`, `nbody`, `short_threads`, `words`) 0.986x to 0.996x over 13 or
15; peak memory and page faults the same. Not measured on Linux.

| What | Where |
|---|---|
| the arenas | `scope_arena.dz`, `scope_pool.dz`, `shared_arena.dz`, `owner_arena.dz` in `crates/dz_project/src/std/memory/` |
| the test | `running_out_of_memory_names_the_line_that_asked` in `crates/dz/tests/run/memory.rs` |
