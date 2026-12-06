---
id: T-0443
title: A parallel for whose passes add to one shared result
milestone: M19
status: open
kind: design
area: concurrency
---

**Parked (the user, 2026-12-06) until a program needs it.** What T-0011 left of the loop:
D-0096's "hole 4". A loop whose passes each add to one result, units adding hits to one
list, is refused today (DZ0430, a pass writes what every pass shares). What works instead
is each pass writing its own slot of a `List`, and a plain loop after it merging the slots
(the ECS battle does this, T-0295). A design would give that a spelling: each pass handed
its own part of the output, merged after the loop in order, as Rayon's `fold` and `map_init`
do. Its spelling, and how results merge, are the user's.

| Where the code is | |
|---|---|
| The refusal | `crates/dz_check/src/check/parallel_for.rs`, `parallel_write` (DZ0430) |
| The design it would extend | `docs/decisions/D-0096-threads-safe-multithreading-built-on-ties.md`, hole 4 |
