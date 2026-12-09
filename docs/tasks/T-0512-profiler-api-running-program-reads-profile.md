---
id: T-0512
title: Profiler: the API a running program reads, Profile::now, zones and the tables
milestone: M14
status: open
kind: feature
area: tooling
---

Part of T-0442's design (settled 2026-12-09), after T-0510 and T-0511.

What a running program reads, to draw in its own window (ImGui): `Profile::now()` and the
difference of two readings; `Profile::zone("physics")`, its own named zones, on every thread;
and the tables the report prints, the hottest functions since a reading, allocations by
line, the zones. With the profiler off it reads zeros and `Profile::zone` compiles to
nothing. `std` has no idea of a frame: the program takes two readings and subtracts.
