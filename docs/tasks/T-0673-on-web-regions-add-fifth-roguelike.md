---
id: T-0673
title: On the web, regions add a fifth to roguelike_frames' peak
milestone: M18
status: done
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

## Done (2026-12-15)

**What it was.** Measured again with the memory growing 64 KiB at a time
(`-sMEMORY_GROWTH_GEOMETRIC_STEP=0 -sMEMORY_GROWTH_LINEAR_STEP=65536` through `DZ_LDFLAGS`),
so its size at exit is the peak to 64 KiB rather than to Emscripten's steps of a fifth:

| turns | regions off | regions on |
|---|---|---|
| 1,000 | 16.4 MiB, 640 ms | 18.0 MiB, 638 ms |
| 5,000 | 16.6 MiB, 1,582 ms | 18.9 MiB, 1,699 ms |
| 20,000 | 16.8 MiB, 5,785 ms | 19.4 MiB, 5,740 ms |
| 40,000 | 16.8 MiB, 10,973 ms | 19.4 MiB, 10,775 ms |

So regions cost 2.6 MiB, 15%, and bought no speed: the time is the same both ways (the
halving reported with T-0506 was a wrong measurement; its 20% was one growth step). The peak
stops growing at about 20,000 turns, so nothing leaks: what is held is bounded and too much.

**Why.** Without the stack, a region's first chunk comes from `malloc` and is at least
`SCOPE_CHUNK`, 64 KiB, then doubles. On the stack a chunk grows `SCOPE_STEP`, 16 KiB, at a
time and only as far as it is used, so the 64 KiB there costs nothing; on the web it is 64 KiB
the page holds for a region of a few hundred bytes. Tried, on the roguelike at 20,000 turns:

| change | peak |
|---|---|
| none | 19.4 MiB |
| a kept chunk is taken only within a quarter of the size wanted | 19.4 MiB |
| first chunk 16 KiB | 17.8 MiB |
| first chunk 4 KiB | 17.5 MiB, slower at 5,000 turns |
| first chunk 16 KiB, no chunk kept by the pool | 17.3 MiB |

**What was kept.** The web's first chunk is 32 KiB (`SCOPE_CHUNK` under `#if OS_WEB` in
`std/memory/scope_arena.dz`); the desktop's stays 64 KiB, since there a region takes heap
chunks too, when its chunk is under another region's. The two others were measured over every
bench program on the web and dropped:

- **No chunk kept** (every chunk back to `malloc`): `server` 3.3 times slower, `game_frames`
  41%, `ecs_frames` 22%, since a threaded page's `malloc` takes a lock. Its peak fell 25 MiB.
- **16 KiB**: `short_threads` 12% slower over ten runs. Each thread's list of a thousand
  numbers grows past 16 KiB on its way to 8, so it took a second chunk.

**Measured**, every bench program built for the web (`--release`) by the last commit's `dz`
and this one's and run under Node 26, the time the best of three runs (ten for those that
moved) and the peak their median. At 16 KiB, every program but those below came out the same,
within the noise of runs of 11 to 400 ms (load_once -10.7%, words +7.1%, parse_then_build
+5.6%, all noise over ten runs). At 32 KiB, over ten runs each:

| program | before | after |
|---|---|---|
| `roguelike_frames` | 762 ms, 18.3 MiB | 760 ms, 17.4 MiB |
| `short_threads` | 149 ms, 16.0 MiB | 150 ms, 16.0 MiB |
| `server` | 9,637 ms, 54.0 MiB | 9,751 ms, 48.1 MiB (twelve runs, nothing else running) |

`server`'s peak varies from run to run with its threads, 36 to 62 MiB, so it is the median of
ten or more.

**The desktop.** The change is under `#if OS_WEB`, so a desktop build's code is the same:
every bench program's C (`dz c --release`), by the two `dz` binaries, is identical but for
`#line` directives and the line numbers in panic locations, which the `#if` moved 11 lines
down in `scope_arena.dz`. So `bench_ab` was not run, nor the pins, which time the same code;
nor anything on Windows, for the same reason.

**Where the code is**

| Piece | Where |
|---|---|
| Regions without the stack | `crates/dz_project/src/std/memory/scope_pool.dz` (`SCOPE_RESERVES`, `ScopePool::holds`) |
| The program measured | `tests/bench_programs/roguelike_frames/` |
| How it was measured | T-0506's task file, and the Done section above |
| The web's first chunk | `crates/dz_project/src/std/memory/scope_arena.dz` (`SCOPE_CHUNK`) |
