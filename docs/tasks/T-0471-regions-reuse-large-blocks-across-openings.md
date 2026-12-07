---
id: T-0471
title: Regions reuse large blocks across openings, so per-frame temporaries cost no malloc
milestone: M22
status: done
kind: feature
area: memory
---

**The user's aim (2026-12-07):** "the regions is like a garbage collector, the user does not
need to worry about it". A game that builds about 4 MiB of temporaries every frame, in lists
that are `let`s of the frame loop's body, should not pay a `malloc` and a `free` for every
large array every frame, nor need the idiom that avoids it: the list kept outside the loop
and `clear()`ed.

**What it was.** A list local to a loop's body is in that body's region (spec §14.6), opened
and released on every pass. Small allocations were bumped into chunks the thread's
`ScopePool` keeps, so they cost nothing after the first pass; but every allocation of 16 KiB
or more (`SCOPE_LARGE`) was a block of its own from `c_malloc`, `c_realloc`'d up through each
doubling and `c_free`d when the region ended, never kept. On Windows a block that size comes
from `VirtualAlloc`, so its pages also faulted back in every frame. T-0104 and T-0117 had
measured keeping large blocks by size class as a third more peak memory, which is why they
were not kept.

**What it is now.** A region that ends gives its large blocks to the pool (at most
`SCOPE_CACHED`, 16, the largest kept; one whose size is under a quarter of its capacity goes
to the heap), but only those that recur: a block the pool gave, or one within twice or half
the size of a block an earlier region gave back to the heap when it ended, whose sizes the
pool remembers (`seen`, `remember`, the last 16). A frame's list therefore pays the heap on
the first two frames and never after, while a temporary used once, loading a level, goes back
to the heap as before. A large request takes the smallest kept block that is big enough; a large block
grows and shrinks where it is while its capacity has room (`resize_large`, which `realloc` and
a `List` of elements that cannot move as bytes both reach through `resize_in_place`); and one
that outgrows its block moves to the next kept block that fits, giving the old back to the
pool if it came from there. A list that doubles from 16 KiB to 4 MiB in a frame therefore
lands in last frame's 4 MiB block and grows in it with no copy. What a region frees while it
is open goes to the heap, as before, even a block the pool gave: keeping those cost `astar`
21% more peak memory (below). A kept block that nothing takes through `SCOPE_CACHE_AGE` (8)
misses, requests the heap had to serve, goes back to the heap. The checking build keeps
nothing, and memory tracking still moves a block it resizes and overwrites the old. This is
the runtime only: §14.6 says nothing of large blocks, and no program's meaning changes.

**Measured** on Windows, `--release` (`docs/log/m22-placement.md`, "Large blocks kept across
a region's openings", has the tables; `tests/bench_programs/FRAME_TEMPS.md` the run): a frame
filling fresh lists went from 2.115 to 0.530 ms with clang and 2.372 to 0.591 ms with gcc,
what the lists kept outside the loop and cleared cost (0.524 and 0.553 ms), at the same peak
memory. The gate's programs keep their peaks: `astar` 11.4 to 11.5 MiB, `words` 34.0 to
33.5, `expr`, `roguelike_frames`, `json` and `frame` unchanged.

**Measured again on Linux** (2026-12-07, a Ryzen 7 H 255, glibc 2.41; the log has the
tables), where the gain is much smaller: glibc already serves a freed large block back from
its own heap, so what Windows paid in `VirtualAlloc` and page faults was never paid here. The
fresh frame went from 0.465 to 0.444 ms with clang and 0.497 to 0.479 ms with gcc, 4%, the
cost of the lists kept and cleared. Three weak points were probed:

- **A temporary used once was held for the rest of the run.** The first version kept every
  block a region held when it ended, and only a region's miss aged a kept block, so a 128 MiB
  temporary followed by 128 MiB built on the heap peaked at 249 MiB where the heap and master
  peaked at 125. That is what the recurrence rule above fixes: 125 MiB again.
  `tests/bench_programs/load_once` is that program, a row of T-0117's gate since.
- **Which list takes which block depends on order.** A small list made before a big one
  could take the big one's kept block. Giving a block only up to eight times the request was
  tried and cost 1% on `frame_temps` and on that order, for the copy into the kept block at
  512 KiB, and measured no gain, since the small list takes back its own block, which
  recurs. Not kept. On that order, a 24 KiB list then a 4 MiB one, built with gcc, the
  branch takes 3% more cycles than master in fewer instructions, the same as the heap
  build; page faults, TLB, L1 and cache misses and code alignment are all level, so the
  cause is not known. With clang the three are level.
- **Each thread has its own pool.** Each keeps at most 16 blocks, and only those that recur
  on that thread, so what it holds is what its regions held when they last ended: memory the
  thread used, not memory it never will. Left as it is.

A program of many calls, each making small strings and lists, is the same on master and the
branch (0.224 s against the heap's 0.419 with clang): small blocks are bumped into chunks
the pool keeps, which T-0117 built, and T-0471 does not change.

## Where the code is

| What | Where |
|---|---|
| The pool of kept large blocks: `take_large`, `give_large`, `trim`; which recur: `seen`, `remember` | `crates/dz_project/src/std/memory/scope_pool.dz` |
| A large block's header (capacity, from-the-pool bit), `new_large`, `realloc_large`, `resize_large`, `free_large`, `release` | `crates/dz_project/src/std/memory/scope_arena.dz` |
| The benchmark: fresh lists every frame against lists kept and cleared | `tests/bench_programs/frame_temps/`, `tools/bench_frame_temps.py`, `tests/bench_programs/FRAME_TEMPS.md` |
| The run test: lists moving among kept blocks, a helper's region mid-frame, more blocks than the pool keeps | `tests/run/region_large_reuse/` |
| A frame of systems that spike and idle, timed frame by frame: what it leaves open is T-0473 | `tests/bench_programs/frame_systems/`, `tools/bench_frame_systems.py` |
| The peak-memory gate it is held to, with `load_once`, the temporary used once | `tools/bench_regions.py` (T-0117), `tests/bench_programs/load_once/` |
