---
id: T-0512
title: Profiler: the API a running program reads, Profile::now, zones and the tables
milestone: M14
status: done
kind: feature
area: tooling
---

Part of T-0442's design (settled 2026-12-09), after T-0510 and T-0511.

What a running program reads, to draw in its own window (ImGui): `Profile::now()` and the
difference of two readings; its own named zones, on every thread;
and the tables the report prints, the hottest functions since a reading, allocations by
line, the zones. With the profiler off it reads zeros and a zone costs
nothing. `std` has no idea of a frame: the program takes two readings and subtracts.

## Where the code is

| What | Where |
|---|---|
| `Profile`, zones and the tables | `crates/dz_project/src/std/profile/` |
| Their numbers | `crates/dz_c/src/runtime.rs`: `dz_native_profile_totals`, `dz_prof_row_sum`, `dz_native_profile_zone_end` |
| Zones in the report's text | `crates/dz/src/profile.rs`: `Zone` |
| Test | `crates/dz/tests/profile.rs`: `a_running_program_reads_its_own_profile` |

## After it landed

A zone was first a value that ended where it was dropped, `Profile::zone("physics")`. The user made it
a block, `#profile("physics") { … }`, which T-0442 built (D-0198).

`#[no_heap]` took any method of a `virtual` one's name for an override of it, so the private
`sort` of `ProfileTables` made `examples/roguelike` a `DZ0437`. Only the methods of related types
are looked at now (`crates/dz_flow/src/no_heap.rs`: `targets`; `tests/run/no_heap`).
