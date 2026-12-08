---
id: T-0494
title: A region that grows under one opened after it takes a heap chunk, not a segment on top
milestone: M22
status: done
kind: bug
area: runtime
---

Found by T-0492's `game_frames` over a long run: with regions on, its peak memory grew with
the run, 5.3 MiB at 1,000 frames, 15.8 at 10,000, 77.9 at 100,000, where the heap's stayed
at 4.9 and 0.4's at 5.7.

The game's world is `main`'s: its lists are in `main`'s region, at the bottom of the
thread's region stack. Each system is a function with a region of its own, on top. When a
system grows the world (`collide` pushes a kill-feed line, sparks, a pickup) and `main`'s
chunk is full, `grow_on_stack` could not extend it in place, since it is not the top
segment, and pushed a new segment on top of the system's. When the system ended its segment
was dead but under the world's, so the top could not come down past it (section 2 of
`docs/memory.md`: nothing under the top is reused), and every later frame opened above it.
Each time the world's chunk filled, the stack kept a whole system's temporaries for the
rest of the game. Removing the kill feed alone made the peak flat (7.4 MiB at 2,500, 10,000
and 30,000 frames).

## The fix

A region whose chunk is not the top segment grows by a heap chunk (section 7: `take`, at
least 64 KiB and doubling), never by a segment on top. Its chunk can only be under a region
opened after it and still open, so a segment there would strand that region's memory.
`grow_on_stack` returns false when `extend` fails on a region that has a chunk, and `grow`
takes the heap chunk it already took for a full stack.

A region whose *first* allocation comes while another is open still takes a segment on top:
it cannot tell that region from one of its own callee's without recording something when
it opens, which costs every region (an opening is four stores, T-0315). Its later growth
is on the heap, so it strands at most once, and only memory that region held then.

## Results

- `game_frames`, 100,000 frames: peak 8.8 MiB, as at 10,000 (it was 77.9), run time 0.99
  of the heap's, 99th percentile 2,346 µs to the heap's 2,367, page faults 9,238 to the
  heap's 123,911 (they were 1,450: with the top able to come down, the decay now trims what
  a spike left; T-0492 has the full table).
- Every program of `tools/bench_memory.py` (Linux, clang, median of 5): run time, peak and
  page faults equal to before within noise; `expr` 87.4 MiB to 86.6 and 1,846 faults to
  1,645.
- `tests/run/region_stack`, rule 8: a region that builds 64 MiB while adding 4,000 lines to
  its caller's list leaves 1 MiB committed when it ends, where it left 65 before.

## Where the code is

| What | Where |
|---|---|
| The rule | `crates/dz_project/src/std/memory/scope_arena.dz` (`grow_on_stack`) |
| The heap chunk it falls back to | `scope_arena.dz` (`grow`), `scope_pool.dz` (`take`, `give`) |
| The test | `tests/run/region_stack/src/main.dz` (rule 8, `outer_grows`) |
| What it documents | `docs/memory.md` sections 2 and 7, and the rule table in 10 |
| The program that found it | `tests/bench_programs/game_frames` (T-0492) |
