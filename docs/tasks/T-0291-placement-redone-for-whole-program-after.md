---
id: T-0291
title: Placement is redone for the whole program after any edit
milestone: M22
status: done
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

**2026-12-01:** the repeated answers are gone (`docs/log/m22-placement.md`, "Placement in
half the instructions"): placement 3,711 M to 1,740 M instructions in the leaf rebuild,
300 to 170 ms, every decision and fingerprint the same on 147 projects. It is still **half
of a rebuild's front end** (1,740 of 3,451 M; the type check, next, is 1,060 M), so what is
left is the question below.

| Also | Where the code is |
|---|---|
| The region check, two thirds of what is left | `analyse_regions`, `crates/dz_flow/src/ties/body.rs` |
| Which modules a build finishes, and each module's record | `Records::select`, `Facts`, `crates/dz/src/reuse.rs` |
| The full lowering a build checks itself against | `DZ_INCREMENTAL=verify`, `Reusing::verify` in `crates/dz/src/cbuild.rs` (the C build, T-0349) |

**Question for the user: may placement run only for the modules an edit reaches?** What one
body's placement reads of other modules' *bodies*, not their interfaces, is what T-0198's
comparison catches today:
- which functions build their result whole (`release::whole_functions`), a fixed point over
  every result function and constructor in the program, read by every caller's skipped
  drops;
- which by-value parameters stay in the call or are stored (`Staying`): only within a module
  and from `std` today, across modules once T-0142 lands;
- every generic body's placement, which every module instantiating it emits.

Owner arenas are decided within the struct's module, and which functions take a placement
from their signatures alone, so neither crosses.

Placing only some modules would need, in place of comparing every body's decisions:
1. a per-module **placement summary** in each module's record (its whole functions, and its
   staying and stored parameters once T-0142 exports them), compared as the interface hash
   is: a changed summary reaches every module above it;
2. placement run for the modules reached, every generic body, and `whole_functions` seeded
   with the recorded answers of the modules not placed;
3. as the net, `DZ_INCREMENTAL=verify` (which emits the whole program and compares it) run
   over a corpus of edit scenarios in which a body edit changes a summary: a callee that
   stops building its result whole, a parameter that stops staying.

The alternatives: **(a)** keep placing everything (170 ms at 100 modules on three cores, and
linear in the program); **(b)** the summaries above; **(c)** cache each file's placement in
`build/`, keyed by its text and a hash of every summary in the program, which keeps T-0198's
comparison as it is but needs the same summaries to key on. Recommended: (b) after T-0142,
whose summaries it would carry; until then (a).

**Decided 2026-12-02 (the user): (b).** Placement runs only for the modules an edit reaches
and every generic body, against a per-module placement summary recorded with each module and
compared as its interface hash is, `whole_functions` seeded from the recorded answers, and
`DZ_INCREMENTAL=verify` over a corpus of edit scenarios as the safety net in place of
comparing every body. T-0142, whose summaries it carries, is done.

**Checked 2026-12-05:** not built. Through the C output, T-0349 measured a one-line edit at
100 modules at 1.53 s, of which placement is still 0.24 s, run whole.

**Done 2026-12-06.** A rebuild places only the modules whose sources changed and every generic
body, against each module's recorded answers (what its bodies tell other bodies' placement)
and a hash of the program-wide answers; any difference places everything, as before. At 100
modules (release) a leaf edit's placement went from 160 to 37.5 ms, the rebuild from 780 to
642 ms. `DZ_INCREMENTAL=verify` places everything too and fails on a difference, over four new
edit scenarios. Why it is sound, and the numbers: `docs/log/m22-placement.md`, "Placement only
for the modules an edit changed".

| Now | Where the code is |
|---|---|
| Placing some bodies, seeding whole functions | `place_partly`, `Partly`, `crates/dz_flow/src/placement.rs`; `whole_functions`, `crates/dz_flow/src/release.rs` |
| A module's answers, and the program-wide ones | `answers`, `shared_answers`, `crates/dz_flow/src/release.rs` |
| The plan, then placing all when a comparison fails | `Selector`, `Plan`, `Planning`, the build block of `analyse_selecting`, `crates/dz_driver/src/lib.rs` |
| Records' answers and whole lists; planning; the verify check | `Records::plan`, `Records::select`, `verify_placed`, `Answers`, `crates/dz/src/reuse.rs` |
| Lowering a module that was not placed | `placements_for`, `crates/dz/src/cbuild.rs` |
| The edit scenarios | `root_function_stops_building_whole` and the three after it, `crates/dz/tests/incremental.rs` |
