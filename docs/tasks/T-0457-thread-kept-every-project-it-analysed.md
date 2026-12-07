---
id: T-0457
title: A thread kept every project it analysed, and the damaged-program test ran out of memory
milestone: M9
status: done
kind: bug
area: editor
where: `dz_driver/src/lib.rs`, `Kept`, `with_kept`, `KEPT_PROJECTS`
---

**Done 2026-12-07.** `tolerant.rs`'s `editor_mode_survives_every_damaged_program` analyses
about 7,000 damaged programs in editor mode on every core, and on 2026-12-06 it started
running out of memory on a 12 GB machine, alone or in the full suite.

No damaged program ran away: the variadic cases still running when memory ran out
finish in under 8 s run on their own. The editor's per-project cache, `KEPT` (each project's
checked bodies, ownership findings and instantiation walks: T-0023, T-0428), is a
thread-local map by the project's path that nothing emptied. An editor has a few projects
open. A test thread analyses every program in `tests/run`, so one thread grew from 134 MB to
560 MB over 114 of them, and sixteen threads passed 8 GB. The layers beside it were already
capped (`KEPT_LAYERS`).

Now a thread keeps at most `KEPT_PROJECTS` (8) projects. The one analysed longest ago is
dropped when a ninth comes. The test's peak went from more than 8 GB (killed by an 8 GB
cgroup cap) to 3.4 GB, in 152 s on 16 cores.

| Where the code is | |
|---|---|
| the per-project cache and its cap | `crates/dz_driver/src/lib.rs`, `Kept`, `with_kept`, `KEPT_PROJECTS` |
| the test that found it | `crates/dz_driver/tests/tolerant.rs`, `editor_mode_survives_every_damaged_program` |
