---
id: T-0511
title: Profiler: memory by line, peaks, what was live at the peak, region sites, leaks
milestone: M14
status: done
kind: feature
area: tooling
---

Part of T-0442's design (settled 2026-12-09), after T-0510.

Allocations charged to the Dazzle line that asked for them, not `std`'s: the compiler passes
the site as it passes `#location`; heap against region, count and bytes; memory in use, its
peak, and what was live at the peak by line; each region site's peak (the regions track
their sites already, D-0156); leaks, as `--track-memory` finds them. In the report and the
JSON.


**Ordinary builds are unchanged.** `std`'s allocators gained code only under `#if PROFILE`, so instead of
timing, the release machine code of each bench program was compared, before and after, clang on
Windows: 16 have the same instructions, some with their functions in another order (json, words, ecs_frames, raytrace, astar,
double_buffer, ecs, expr, frame, frame_systems, frame_temps, game_frames, generics, load_once,
nbody, parse_then_build). roguelike_frames, server and short_threads were not compared.

**Checked over the corpus**: `tests/run` profiled, half with clang and half with gcc, prints what it
printed, and only programs that exit early report memory as held.

## Where the code is

| What | Where |
|---|---|
| The line a statement is at, `dz_prof_at`; its restoring at each way out | `crates/dz_c/src/lower.rs`: `line_of`, and the end of `function`; `ir.rs`: `PROFILE_LINE`, `drop_idle_lines` |
| Each region's name for the report | `lower.rs`: `open_region` |
| The tables, the heap block's header, the peak, the JSON | `crates/dz_c/src/runtime.rs`, "Memory (T-0511)" and `dz_prof_write_memory` |
| What `std` tells it | `crates/dz_project/src/std/memory/`: `c_heap.dz` (the natives), `heap.dz`, `scope_arena.dz` (`hold`), `shared_arena.dz`, `owner_arena.dz`, each under `#if PROFILE` |
| The report as text, and runs added up | `crates/dz/src/profile.rs`: `Memory` |
| Tests | `crates/dz/tests/profile.rs`, `profile.rs`'s own |
