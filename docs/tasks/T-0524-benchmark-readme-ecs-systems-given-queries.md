---
id: T-0524
title: "A benchmark of the README's ECS: systems given queries in a parallel block, results kept in the world each frame"
milestone: M15
status: done
kind: feature
area: bench
---

**Found on 2026-12-09** by the ECS of T-0525: four costs that program met were in no
benchmark, because each benchmark avoids the shape that meets them.

| What the ECS met | Why no benchmark saw it |
|---|---|
| The query of `examples/ecs` looks each pool up twice (T-0519) | examples are built and run, never timed; the benchmark's copy was fixed by T-0436 and nothing tied the two |
| A world lent to a `parallel` block is built on the heap, and every list made for it too (T-0521) | `tests/bench_programs/ecs` keeps the world out of its blocks on purpose (`src/main.dz`, the comment above `separate_parallel`: a pass "would lend" it): it copies components into local lists and runs `parallel for` over those. `examples/ecs`'s README shows the other form, `parallel { move_entities(world.query<…>()) … }`, and its world is on `Allocators::Global` |
| A big list built each frame and stored in the world, replacing last frame's, costs fresh pages every frame (heap), or a discard and refault (region, T-0522) | `frame_temps` builds 4 MiB lists as `let`s in the loop's body and drops them there, which the region stack keeps; `frame` clears and refills one long-lived list; the benchmark ECS has 600 units, so its lists are a few KiB, under the 64 KiB slot and 256 KiB discard sizes |
| Small generic methods are not inlined without `#[inline]` (T-0523) | the benchmark's ECS library marks every one |

## What to build

A benchmark program, or a mode of `ecs`, written as a user would write it from
`examples/ecs`'s README:

- systems stored as `fn(w: &mut World) kills w lends w`, some running others in a
  `parallel` block, each given only its query;
- a snapshot each frame, built fresh and stored in the world as a resource, replacing the
  last, at 50,000 or more entities so the lists pass the slot and discard sizes;
- the library written without `#[inline]`, or measured both ways;
- its C++ and Rust halves written the obvious way, as the others are, and its time and page
  faults in `tools/bench_memory.py`'s tables.

The langbench ECS (outside this repository) is a starting point: 10 components, 11
systems, two stages run in parallel, 60,000 units over 200 frames.

## What was built (2026-12-09)

`tests/bench_programs/ecs_frames`, in three languages, all printing the same checksum:

- **Dazzle:** a copy of `ecs`'s library in `libs/ecs`, with no `#[inline]` and systems stored
  as `fn(w: &mut World) kills w lends w` (`step` lends too). `physics` runs movement, ageing
  and healing in a `parallel` block, each given only its query; `snapshot` builds a
  60,000-entry `List<Seen>` (1.2 MB) and a count per cell fresh each frame and stores both
  with `set_resource`, dropping last frame's; `combat` and `present` read them; `expire`
  replaces the dead and the old, about 1,500 units a frame. The world is built on
  `Allocators::Global()`, as T-0521 describes (checked in the generated C).
- **C++:** includes `../ecs/ecs.hpp`, and runs the three on `std::thread`s.
- **Rust:** one version, `idiomatic`, on a copy of `ecs`'s `ecs.rs` (the suite copies the
  crate alone before building it, so no path reaches `ecs`'s); the three on
  `std::thread::scope`, and `combat` takes the crowd out of the world while it walks.
- Integer arithmetic only, so no `cxx_flags.txt`. `quick_args.txt` is `2000 20`, which
  `whole_program_benchmarks_agree_with_their_cpp_halves` runs. `tools/bench_memory.py` lists
  it, so the next recorded memory run has its peak and page faults. The 0.4 release builds it
  too, with the same checksum.

One run through `tools/bench_programs.py`, Linux, Ryzen 7 H 255, clang++, 5 runs, not
recorded: Dazzle 0.71x C++'s time and 0.90x Rust's. So on this machine the shape costs
Dazzle nothing against the others; what the ECS met on Windows (T-0522, T-0525) is for a
Windows run of it to show.

## Where the code is

| Piece | Location |
|---|---|
| The benchmark programs and how they are run | `tests/bench_programs/README.md`, `tools/bench_programs.py` |
| The ECS benchmark, which keeps the world out of its blocks | `tests/bench_programs/ecs/src/main.dz`, `separate_parallel`, `fight_parallel` |
| The form the README shows | `examples/ecs/README.md`, `examples/ecs/src/main.dz` |
| The memory programs' tables | `tools/bench_memory.py` |
| The program | `tests/bench_programs/ecs_frames/` (`src/main.dz`, `libs/ecs`, `main.cpp`, `rust/`) |
