---
id: D-0047
title: The standard allocators
status: decided
revised: r50 (D-0057), r251 (T-0159)
---

**Revised since, by r251 (T-0159, the user, 2026-12-06):** `Allocators::Temp` and `TempArena` are deleted, and the `Allocator` trait and `Allocators::Global` are `std`'s alone: no program names an allocator, and one that wants raw memory imports `stdlib.h` with a recipe (§14). Memory tracking stays, over `std`'s heap.

**Revised since, by r50 (D-0057):** `std` is a dependency like any other and must be listed; nothing of it is in scope without that (§3.2). The rest is the decision as it was made; the spec is what the language is now.

**`Allocators::Global` and `Allocators::Temp`, no `Arena` for now; memory tracking is opt-in.** Global is `malloc`/`free`; Temp is a per-thread arena reset where the program chooses. The `Allocator` trait takes `&mut self` — an arena changes on every allocation — and its methods end in `loc: SourceLocation = #location`, which containers forward, so tracking reports name user code. Tracking is off in every build mode until `[build] track_memory = true` or `--track-memory` turns it on, and then reports leaks at exit, double and foreign frees, a free whose size or alignment differs from the allocation, and poisons Temp's memory on reset so a stale read shows. The allocator types are in the prelude; larger stdlib areas are imported modules (§14)

**Superseded in part by D-0091 (r81, 2026-10-27, by the user):** `Allocators::Temp` is no longer for user code, since the compiler places memory (§14.6); `Global`, `Temp` and the `Allocator` trait stay in `std`, for writing containers. Memory tracking is unchanged.
