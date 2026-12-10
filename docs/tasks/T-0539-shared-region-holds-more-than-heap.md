---
id: T-0539
title: "A shared region holds more than the heap would: power-of-two blocks and the blocks a growing array leaves"
milestone: M22
status: done
kind: feature
area: memory
---

The shared region (T-0521, D-0161) made the lent world fast, and held more than the heap did:
`ecs_frames` with its world lent peaked at 17.7 MiB against 12.5 with the world not lent, in
an ordinary region, and the langbench ECS committed 45.5 MiB where the heap's had 34.9. The
extra bought nothing: the ordinary region was as fast with less. Two causes, both in
`SharedArena`'s big blocks:

- **Every big block was rounded up to a power of two**, so a 1.4 MB list held 2 MiB.
- **Every block a growing array left behind was kept** to the scope's end: a component array
  that doubled to 1 MB left 64, 128, 256 and 512 KiB blocks that nothing asked for again.

## Fixed

- A big block is a `malloc` of the size asked, its capacity in its header.
- Growing past its capacity, a block takes the smallest kept block that holds it and is at most
  four times the size (`SHARED_GROW_SPARE`), or else grows by the heap's `realloc`. The block
  it leaves goes back to the heap, not to the kept lists.
- A block asked for new takes the smallest kept block at most twice its size
  (`SHARED_NEW_SPARE`), as rounding to a power of two at most doubled it.

Each bound was measured, on the langbench ECS serial run (Windows, clang, median of 10):

| Growing may take a kept block | Peak commit | Page faults | Time |
|---|---:|---:|---:|
| Before: powers of two, all kept | 45.5 MiB | 11,549 | 0.459 s |
| Up to 2x | 37.1 MiB | 41,868 | 0.488 s |
| Up to 4x | 40.1 MiB | 13,610 | 0.445 s |
| Any size | 45.5 MiB | 15,271 | 0.439 s |

With no bound on what a new block takes, a 480 KB list took the 2 MB block the snapshot had
left, and the snapshot took fresh memory: the arena ended the run keeping ten 2 MiB blocks,
where with its systems in `parallel` it kept two. With growth held to twice, the snapshot grew
through the heap's 1 MB step every frame and faulted it in.

**Results.** `ecs_frames`, world lent, snapshot fresh: 17.7 to 14.2 MiB, 1.114 to 1.074 ms a
frame, page faults the same (the heap's 13.9 MiB). The langbench ECS: serial 45.5 to 40.2 MiB
commit, 0.459 to 0.445 s; parallel 44.1 to 34.4 MiB, below the heap's 37.6.

**What it costs.** The parallel run is 4 to 5% slower, 0.417 to 0.439 s, and its page faults
rise from 147,000 to 165,000-180,000; growing by `malloc` and a copy instead of `realloc`
changes neither. The faults are not the arena's: in that run, each frame's results of `scan`
and `draw` are made inside the `parallel` block, so on the heap (D-0161 leaves them there),
and they were already 147,000 of its faults. Blocks the arena gives back to the heap now share
it with those lists. Placing those results somewhere kept is the fix for both.

## Where the code is

| What | Where |
|---|---|
| The arena: `take_kept`, `big_alloc`, `grow_big`, `hold`, `unhold`, `big_free` | `crates/dz_project/src/std/memory/shared_arena.dz` |
| `realloc`, which calls `grow_big` when a big block outgrows its capacity | the same file, `impl Allocator for SharedArena` |
| How it is documented | `docs/memory.md` section 11 |
| The benchmark that holds it | `tools/bench_ecs_frames.py`, `tests/bench_programs/ecs_frames` |
