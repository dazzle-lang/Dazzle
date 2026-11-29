---
id: T-0291
title: Placement is redone for the whole program after any edit
milestone: M22
status: open
kind: deferral
area: ownership
---

At 100 modules (`tools/bench_scale.py`, debug, clang, 2026-11-29) a rebuild after a one-line
change takes 0.90 s, of which 0.65 s is Dazzle's front end and **316 ms is placement**, as much
as in a build from clean. Ownership, run for the modules an edit can affect (T-0197), takes
18 ms. A crate per module in Rust takes 0.22 s for the same edit.

| What | Where the code is |
|---|---|
| Placement run over every body, before modules are chosen | `analyse` in `crates/dz_driver/src/lib.rs` |
| Placement itself | `dz_flow::placement::place` |

It runs first because each body's decisions are part of what a build compares to choose which
modules to finish (T-0198), so a cache has to key on what a body's placement reads. Find where
the time goes before caching: it may be a repeated answer, as the ownership check's was.
Type checking (155 ms) and parsing (70 ms) are whole-program too.

**2026-11-29:** what ties rewrite and whether a copy can be placed are now kept with the type
table, and placement takes 218 ms. What is left is the region check (two thirds) and skipped
drops. Running it only for the modules an edit reaches would replace the safety net of
T-0198, which compares every body's placement: decide that first.
