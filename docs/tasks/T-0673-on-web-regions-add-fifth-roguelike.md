---
id: T-0673
title: On the web, regions add a fifth to roguelike_frames' peak
milestone: M18
status: open
kind: bug
area: memory
---

**Found 2026-12-16 with T-0506.** `roguelike_frames` (the roguelike's frame loop, default
inputs, `--release`), built for the web with Emscripten 7.0.5 and run under Node 26, its peak
taken as the size of its WebAssembly memory at exit (which only grows):

| | Regions off (`DZ_REGIONS=0`) | Regions on |
|---|---|---|
| Web | 11.86 s, 19.3 MiB | 6.07 s, 23.1 MiB |
| Linux desktop, clang | 3.98 s, 12.6 MiB | 4.11 s, 11.9 MiB |

Same checksum in all four, 105845953. On the web regions halve the time, since Emscripten's
`malloc` is slow, and add 3.8 MiB, 20%, to the peak: past the user's cap for memory bought
with speed (2% of peak for each 1% faster, never more than 10% or 4 MiB, 2026-12-11). On the
desktop they cost nothing.

**Why it may be.** The web has no region stack (`SCOPE_RESERVES = false` in
`std/memory/scope_pool.dz`, the user's call 2026-12-09, T-0479): every region takes its
chunks from the heap from the start, and keeps what it took for the next region opened at
its site. What a region keeps is sized for a desktop, where a chunk kept is address space
committed as it is used; on the web it is memory the page holds until it closes, since a
WebAssembly memory never shrinks. Not measured: which sites keep what, or how the peak
moves with the length of the run.

**What to do.** Measure first: the peak against the number of frames (if it grows with them,
something is kept that should not be), and which regions keep chunks, with `TRACK_MEMORY`
or the `dz profile` memory view. Then, for a target without the stack only, keep less: fewer
or smaller chunks kept, or none past a frame's worth. Every row of `tools/bench_ab.py`
measured on the desktop must not move, since the change is the web's alone; the web has no
pins yet, so its numbers go in this task.

**Where the code is**

| Piece | Where |
|---|---|
| Regions without the stack | `crates/dz_project/src/std/memory/scope_pool.dz` (`SCOPE_RESERVES`, `ScopePool::holds`) |
| The program measured | `tests/bench_programs/roguelike_frames/` |
| How it was measured | T-0506's task file |
