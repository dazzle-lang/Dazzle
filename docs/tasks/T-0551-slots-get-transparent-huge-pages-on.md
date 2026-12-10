---
id: T-0551
title: Slots get transparent huge pages on Linux, about 1 MiB more for each array in one
milestone: M22
status: open
kind: feature
area: memory
---

**Found on 2026-12-10**, measuring `ecs_frames`' forms (T-0549) on Linux (Debian 13, kernel
6.12, transparent huge pages `always`). A world kept in an ordinary region for the whole run
(`alone`, `buffered`) peaks about 28 MiB above the same world in the shared region or on the
heap, and runs about 6% slower a frame.

## What was measured

Peak resident memory of `ecs_frames` after building its world, with no frames (`<units> 0 fresh
<world>`), clang, `--release`:

| Units | `lent` (shared region) | `alone` (ordinary region) |
|---:|---:|---:|
| 3,000 | 2.3 MiB | 2.4 MiB |
| 10,000 | 3.6 MiB | 32.6 MiB |
| 60,000 | 8.2 MiB | 34.8 MiB |
| 120,000 | 13.9 MiB | 35.5 MiB |

The jump is between 3,000 and 10,000 units, where the world's arrays pass `SCOPE_BIG` (64 KiB)
and move to slots, and it is the same at every size after: about 30 MiB for about thirty
arrays. It is flat over the frames (1 to 400). During a run, `/proc/<pid>/smaps_rollup` shows
36 MiB of the 40 MiB resident as `AnonHugePages`. A slot is its own 256 MiB reservation
(`SCOPE_SLOT`), committed 64 KiB at a time (`SCOPE_SLOT_STEP`), but with transparent huge pages
`always` the kernel backs the first page an array touches with a 2 MiB page.

## To do

- Confirm it: the same run with `MADV_NOHUGEPAGE` on the slots' reservation, or with
  `/sys/kernel/mm/transparent_hugepage/enabled` at `madvise` (a machine-wide setting, so only to
  confirm), should bring `alone` down to `lent`'s peak.
- If confirmed, `madvise(MADV_NOHUGEPAGE)` the slots where they are reserved, on Linux only
  (`dz_native_pages_reserve`, or where `ScopePool` reserves `m_slots`). Measure the time too: a
  big array may gain from huge pages (fewer TLB misses), and here the region form was 6%
  slower, not faster. Perhaps a slot past some size keeps them.
- The region stack itself is one reservation too; whether it gets huge pages the same way is
  worth a look at the same time.
- Windows has no transparent huge pages, so this is a Linux cost; macOS does not either.
  T-0522's Windows table had the region world's working set 16 MiB above the heap's, which is
  something else, if anything.

## Where the code is

| Piece | Location |
|---|---|
| Slots: how many, how big, what one commits | `crates/dz_project/src/std/memory/scope_pool.dz`: `SCOPE_SLOTS`, `SCOPE_SLOT`, `SCOPE_SLOT_STEP`, `grow_slot` |
| Reserving and committing pages | `crates/dz_c/src/runtime.rs`: `dz_native_pages_reserve`, `dz_native_pages_commit` |
| A big array moved to a slot | `scope_arena.dz`: `realloc`, `alloc_slot` |
| The program and its forms | `tests/bench_programs/ecs_frames`; `tools/bench_ecs_frames.py` |
