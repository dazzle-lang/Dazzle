---
id: T-0492
title: "A real-time game under load: thousands of entities and a draw list sorted every frame, run long"
milestone: M22
status: open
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
