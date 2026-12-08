---
id: T-0492
title: "A real-time game under load: thousands of entities and a draw list sorted every frame, run long"
milestone: M22
status: done
kind: feature
area: runtime
---

T-0491 ran the roguelike, the largest real program there is, for up to 200,000 turns
(833,580 frames): the region stack was level with every value on the heap and with 0.4 in
run time, frame times and peak memory, and nothing grew in it. But the roguelike is
turn-based: a frame takes 13 µs and the program holds a few MiB, so a region has little to
do there. The case the region stack is for, a real-time game whose systems build large
temporaries every frame, is measured only by `frame_systems`, which was written for the
benchmark (0.54 of C++'s time, 1.14 of Rust's, and 1.6 million page faults to 14 thousand
on Windows against 0.4).

What is missing is a program in between: shaped like a real game rather than like a
benchmark, under real-time load, and run long. Proposed, so that no question is left:

- `tests/bench_programs/game_frames`, Dazzle only, beside `roguelike_frames`: a top-down
  arena with 5,000 to 20,000 entities (movers, projectiles, pickups) in an ECS-like store of
  lists, a uniform grid rebuilt each frame for collisions, a draw list built from what is on
  screen and sorted by layer and depth every frame, particle bursts that spawn thousands of
  short-lived particles at once, and a HUD of formatted strings. Entities come and go, so the
  population and the temporaries' sizes change from frame to frame, with occasional spikes
  (a wave spawning, a level loading) as `frame_systems` has.
- Deterministic (a seeded `Rng`), a checksum over the simulation, its frames timed as
  `roguelike_frames` times them (`Frames`, a histogram: no list that grows with the run).
- `tools/bench_long_run.py` takes the program as an argument, and runs this one at 1,000,
  10,000 and 100,000 frames, against the heap and 0.4: does the 99th percentile stay flat,
  does peak memory, do page faults stay per-frame-constant once warm.
- On Linux here, and on Windows (`cl`), where page faults cost more and the heap gives large
  blocks back.

## Where the code is

| What | Where |
|---|---|
| The long-run driver | `tools/bench_long_run.py` (T-0491) |
| How a frame is timed without a list | `tests/bench_programs/roguelike_frames/src/main.dz` (`Frames`) |
| The synthetic frame it should not repeat | `tests/bench_programs/frame_systems/src/main.dz` |
| The region stack | `crates/dz_project/src/std/memory/scope_pool.dz`, `docs/memory.md` |

## Done (2026-12-08)

`tests/bench_programs/game_frames`: two armies of up to 20,000 units in a 128×128 arena of
walls grown by a cellular automaton, each army steering by a flow field towards the other
(a breadth-first search every 20 frames), shooting, colliding through a grid of buckets
rebuilt every frame, bursting into up to 60,000 sparks, drawn through a list of 64-bit keys
(layer, depth, texture) sorted every frame and batched, with a 256×256 minimap, up to 200
formatted health labels, a score and a kill feed, an autosave written to a string every
1,000 frames, waves of 1,500 to 5,000 units and a new level every 2,500 frames. Every
system is a function, so each has its region; the world is `main`'s. A frame takes about
half a millisecond. `tools/bench_long_run.py --program game_frames` runs it at 1,000,
10,000 and 100,000 frames (`--lengths`), against the heap and 0.4.

What it found, before T-0494 (clang 19, Ryzen 7 H 255, median of 3):

| Frames | Build | Run / heap | p50 | p99 | Peak | Page faults |
|---:|---|---:|---:|---:|---:|---:|
| 1,000 | current | 0.97 | 438 µs | 855 µs | 5.3 MiB | 589 |
| 10,000 | current | 0.94 | 614 µs | 2,959 µs | 15.8 MiB | 1,421 |
| 100,000 | heap | 1.00 | 780 µs | 2,368 µs | 4.9 MiB | 123,909 |
| 100,000 | current | 0.98 | 762 µs | 2,321 µs | **77.9 MiB** | 1,450 |
| 100,000 | 0.4 | 1.36 | 1,077 µs | 3,618 µs | 5.7 MiB | 1,256 |

Run time and frame times were the heap's or better, 0.4's a third slower; but the region
stack's peak grew with the run, which is what this task was for. The world, in `main`'s
region, grew inside each system's region (kill-feed strings, sparks, pickups); its chunk was
not the top, so it took a segment on top of the system's, and when the system ended its
memory was under the world's and the top could not come down. Fixed by T-0494; after it,
the same run:

| Frames | Build | Run / heap | p50 | p99 | p99.9 | Peak | Page faults |
|---:|---|---:|---:|---:|---:|---:|---:|
| 1,000 | heap | 1.00 | 449 µs | 895 µs | 1,128 µs | 2.9 MiB | 605 |
| 1,000 | current | 0.98 | 442 µs | 871 µs | 1,138 µs | 6.5 MiB | 337 |
| 1,000 | 0.4 | 1.22 | 562 µs | 1,028 µs | 1,177 µs | 3.0 MiB | 495 |
| 10,000 | heap | 1.00 | 645 µs | 3,138 µs | 3,454 µs | 4.1 MiB | 39,142 |
| 10,000 | current | 0.95 | 616 µs | 2,981 µs | 3,280 µs | 8.8 MiB | 1,179 |
| 10,000 | 0.4 | 1.40 | 875 µs | 4,538 µs | 4,970 µs | 4.8 MiB | 974 |
| 100,000 | heap | 1.00 | 781 µs | 2,367 µs | 3,104 µs | 5.0 MiB | 123,911 |
| 100,000 | current | 0.99 | 769 µs | 2,346 µs | 3,039 µs | 8.8 MiB | 9,238 |
| 100,000 | 0.4 | 1.35 | 1,076 µs | 3,616 µs | 4,634 µs | 5.8 MiB | 1,257 |

- **It scales.** From 10,000 frames to 100,000 the region stack's peak stays at 8.8 MiB and
  its 99th percentile at the heap's; the heap's and 0.4's peaks grow by a MiB with the
  armies. It is level with the heap in run time at every length, and 0.4 takes 1.35 to
  1.40 of its time: the faster frame here is the sort and the rest of this release's work
  as much as the stack.
- **Page faults**: 9,238 over 100,000 frames, the heap's 123,911. They grow by about one
  every ten frames once warm, where they did not before T-0494: with the top able to come
  down, the decay now trims what a spike (a level, an autosave) left, and the next spike
  faults it back. A frame's worth of memory every few hundred frames.
- **The cost is 3.8 MiB more than the heap**: what the recurring sites keep, the price of
  their faults (`docs/memory.md` section 9).
- **The frame times' shape is the game's, not memory's**: the 99th percentile is a frame of
  20,000 units in close combat, and it is the same within 1% for heap and stack.

Found on the way: T-0493 (an `if` joining a list element with an integer literal is
refused as `void`, worked around here) and T-0495 (a value freed in a long-lived region is
kept until it ends: the kill feed's strings are reused, since a `String` grows by
`realloc`, which takes holes, but a `Box` is not). Not run on Windows yet: it is in
`tools/bench_long_run.py`, for the next run on the user's machine.

