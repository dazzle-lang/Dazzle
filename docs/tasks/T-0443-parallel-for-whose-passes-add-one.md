---
id: T-0443
title: A parallel for whose passes add to one shared result
milestone: M19
status: done
kind: feature
area: concurrency
---

**Built 2027-01-01** (r565, D-0289): `parallel for &u in units into all { all.hits += u.hits }`, and `std`'s trait `Merge`.

**Parked (the user, 2026-12-06) until a program needs it.** What T-0011 left of the loop:
D-0096's "hole 4". A loop whose passes each add to one result, units adding hits to one
list, is refused today (DZ0430, a pass writes what every pass shares). What works instead
is each pass writing its own slot of a `List`, and a plain loop after it merging the slots
(the ECS battle does this, T-0295). A design would give that a spelling: each pass handed
its own part of the output, merged after the loop in order, as Rayon's `fold` and `map_init`
do. Its spelling, and how results merge, are the user's.

| Where the code is | |
|---|---|
| The parser | `crates/dz_parse/src/stmt.rs`, `parse_for_into`; `ForStmt.into` |
| What it is written out as | `crates/dz_check/src/check/parallel_into.rs`; called in `check/for_loop.rs` |
| One range of the passes | `For.one_of` in `crates/dz_hir/src/lib.rs`; `dz_parallel_one` in `crates/dz_c/src/runtime/workers.c` |
| `std` | `sync/merge.dz`, `collections/merge_collections.dz` |
| The refusal of a write to what every pass shares | `crates/dz_check/src/check/parallel_for.rs`, `outer_written` (DZ0430) |
| Tests | `tests/run/parallel_into`, `tests/errors/parallel_into_*.dz`, `tests/fmt`, `tools/fuzz_parallel.py` |
