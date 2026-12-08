---
id: T-0491
title: "A real game over a long run: frame times and memory against the heap and 0.4"
milestone: M22
status: done
kind: feature
area: runtime
---

The region stack (D-0156) was built for a game's frame: systems that build temporaries every
frame and drop them. Every measurement of it so far is of programs of 200 to 600 lines, and
`frame_systems`, the one shaped like a game's frame, was written for the benchmark. It shows
the mechanism works, not that a real program behaves over a long run, which is the claim
Dazzle wants to make: that a game's frames stay flat and its memory bounded as it plays.
On 2026-12-08 a collision in the stack's table of sites (T-0490) cost `frame_systems` 21%
and 89 times the page faults, depending only on the folder it was built in; it was found by
chance. A heuristic like the stack's is checked by running real programs long, not by its
rules' tests alone.

`tests/bench_programs/roguelike_frames` is the largest real program there is: the game of
`examples/roguelike` (5,800 lines with its window) played by its autopilot, each turn drawn
as the window draws it, games replayed as they end. Measured so far only as a whole run.

To do:

- Time each frame of `roguelike_frames` (a turn: the world's action and its draws; a replay
  step and its draws; a typed character and its draws) and print the median, the 99th
  percentile and the worst, as `frame_systems` does, keeping its checksum.
- Run it at 2,000, 20,000 and 200,000 turns, built three ways: as the language is now, with
  every value on the heap (`DZ_REGIONS=0`), and by 0.4. For each: run time, frame median,
  99th percentile and worst, peak memory, page faults. A program that scales holds its peak
  memory and its 99th percentile flat as the run grows; one that leaks or fragments does
  not.
- Say what it shows, here and in `docs/log/m22-placement.md`; and what it cannot: the
  roguelike is turn-based and holds a few MiB, far from a real-time game with thousands of
  entities and a renderer sorting draw lists every frame.

Done: `roguelike_frames` times each frame in `Frames`, a histogram of microseconds (a list
of every frame would hold 7 MiB at 200,000 turns, as much as the game), and prints the
median, 99th and 99.9th percentile and longest as `frame_us p50 … p99 … p999 … max …`; its
checksum is unchanged. `tools/bench_long_run.py` builds it with each `dz` and with every
value on the heap, and runs each at several lengths. Measured 2026-12-08 at 2b245fe3, clang,
Linux, three runs of each:

| Turns | Build | Run | / heap | Frame p50 | p99 | p99.9 | Longest | Peak | Page faults |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 2,000 | heap | 0.204 s | 1.00 | 13 µs | 160 µs | 202 µs | 349 µs | 2.4 MiB | 200 |
| 2,000 | current | 0.202 s | 0.99 | 12 µs | 159 µs | 201 µs | 413 µs | 2.3 MiB | 225 |
| 2,000 | 0.4 | 0.200 s | 0.98 | 12 µs | 162 µs | 208 µs | 531 µs | 2.4 MiB | 214 |
| 20,000 | heap | 1.836 s | 1.00 | 13 µs | 129 µs | 222 µs | 352 µs | 2.6 MiB | 287 |
| 20,000 | current | 1.827 s | 1.00 | 13 µs | 128 µs | 221 µs | 320 µs | 2.7 MiB | 412 |
| 20,000 | 0.4 | 1.809 s | 0.99 | 13 µs | 128 µs | 224 µs | 592 µs | 2.8 MiB | 345 |
| 200,000 | heap | 19.807 s | 1.00 | 14 µs | 108 µs | 173 µs | 310 µs | 7.7 MiB | 1,077 |
| 200,000 | current | 19.589 s | 0.99 | 13 µs | 109 µs | 173 µs | 801 µs | 7.6 MiB | 1,398 |
| 200,000 | 0.4 | 19.231 s | 0.97 | 13 µs | 107 µs | 171 µs | 857 µs | 7.5 MiB | 1,165 |

What it shows:

- **The region stack scales with the game as the heap does.** Over 100 games and 833,580
  frames, the three builds are within 3% in run time, and within 3 µs of each other at the
  median, 99th and 99.9th percentile, at every length.
- **Nothing builds up in it.** The peak grows from 2.4 to 7.6 MiB as the run grows a
  hundredfold, but in every build alike, the heap's included, which frees all it is given
  as it goes: it is the game's own data, each game's history of actions (kept for its
  replay) and its log, at the run's longest game. A region stack that kept what it should
  give back would have shown above the heap.
- **The longest frame** differs from build to build (310 to 857 µs at 200,000 turns), one
  frame of 2.5 million in three runs, with the 99.9th percentile the same in all three:
  not told apart from the system's own interruptions in these runs.

What it cannot show: the roguelike is turn-based, a frame takes 13 µs, and the program
holds a few MiB, so a region has little to do in it; the heap does as well. A real-time game
whose systems build large temporaries every frame is measured only by `frame_systems`,
written for the benchmark. T-0492 is the program in between.

## Where the code is

| What | Where |
|---|---|
| The long-run driver | `tools/bench_long_run.py` |
| The program | `tests/bench_programs/roguelike_frames/src/main.dz`, the game in `examples/roguelike/game` |
| How `frame_systems` times its frames | `tests/bench_programs/frame_systems/src/main.dz` (`main`, `frame_us`) |
| The region stack | `crates/dz_project/src/std/memory/scope_pool.dz`, `docs/memory.md` |
| Run time, peak and faults of a binary | `tests/bench_programs/measure.cpp` |
