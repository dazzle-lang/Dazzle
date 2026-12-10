---
id: T-0532
title: std's own memory has tests of its own: the arenas and the heap, one call at a time
milestone: none
status: open
kind: feature
area: stdlib
---

**What is missing.** T-0159 (r251) made the allocators `std`'s own: `Allocator`,
`Allocators::Global`, `Heap`, `ScopeArena` and `OwnerArena` are `pub(module)`, so no
program names them. Until then `tests/run/region_arena` drove `ScopeArena` by hand, and
those checks went with it, since no program can write them now:

- 10,000 small allocations across doubling chunks, each keeping what was written to it,
  every one aligned;
- the last small allocation given back and handed out again, and `realloc` of it growing in
  place;
- `resize_in_place` on the last allocation, refused on an earlier one, and the last growing
  in place past 16 KiB ("into large true", D-0156, T-0477);
- an alignment of 64 kept in a chunk;
- a second arena taking the first's chunk back from the per-thread pool;
- a block of 30,000 bytes the heap's, aligned to 16, and freed at once; one of 5 MB.

The old expected lines were `small 10000 intact true aligned true`, `given back true grown in
place true`, `resized last true earlier false into large true`, `align 64 true`, `chunk
reused true`, `large block 3 aligned true` and `huge 3`; the program is in git history
before T-0159's commit (`git show <T-0159's commit>^:tests/run/region_arena/src/main.dz`,
`small_allocations` and `pool_reuse`).

`region_arena` still covers what goes through the compiler's placement, `region_stack`
the region stack's rules, and `std_clauses_hold_under_check_trusted` std's clauses. What is
untested is the arena's API, one call at a time.

**What it would take.** A way to run Dazzle code that `std` itself declares, so it sees
`std`'s `pub(module)` items: for instance a `std` source file of test functions, compiled
only for the test (a `#if` on a flag that no program sets, as `TRACK_MEMORY` is std's, spec
§12.10), and a `dz/tests/run.rs` test that builds a program calling one `pub` entry point
under that flag. Any such mechanism is compiler-internal and must not give programs a way to
name an allocator; whether it is a flag, a hidden manifest key or a test-only std file is
this task's to choose, and none is a language change.

**Where the code is**

| Piece | Where |
|---|---|
| The arena and the heap | `crates/dz_project/src/std/memory/scope_arena.dz`, `scope_pool.dz`, `heap.dz`, `owner_arena.dz` |
| `std`'s files, in order | `STD_SOURCES` in `crates/dz_project/src/lib.rs` |
| `std`'s flags (`TRACK_MEMORY`, `check_trusted`) | `crates/dz_driver/src/cfg.rs` |
| The run tests | `crates/dz/tests/run.rs`, `tests/run/region_arena` |
