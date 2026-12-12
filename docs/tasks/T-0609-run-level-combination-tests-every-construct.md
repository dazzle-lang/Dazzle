---
id: T-0609
title: Run-level combination tests: every construct against every shape it meets, built and run
milestone: none
status: open
kind: feature
area: testing
---

The two worst findings of 2026-12-12 each live in one combination that no test had:

- T-0568: `or return` was tested in functions returning nothing or `!->`, never in one
  returning an optional.
- T-0569: a derived struct's drop was tested when it had fields to drop, never when it had
  nothing of its own.

Tests are written by whoever builds a feature, for the cases they think of, so a construct is
tested in the shapes it was built for and not in the others. The feature matrix
(`crates/dz_driver/tests/feature_matrix/`) already crosses every construct with every context,
but it stops at checking: it never builds or runs a program, so it cannot see wrong C.

The work: a run-level matrix, generated rather than written by hand, that crosses a construct
with the shapes it meets, builds each program with each C compiler (warnings as errors, T-0607),
runs it, and compares its output with what the construct should do. A first set of axes:

- every way out of a function (`return`, `or return`, `!` propagation, falling off the end,
  `or unreachable`) × every result type (nothing, a value, `T?`, `(&T)?`, `!-> T`, a struct, a
  `String`);
- every drop shape (own `drop`, fields that need one, neither) × every inheritance shape (no
  base, a base with a drop, a chain of bases);
- every place a value lives (local, field, list element, region, heap) × every way it leaves
  (move, `take`, `replace`, return, `sends`).

Each cell is a short program whose expected output follows from the spec's rule, so a cell that
fails names the rule and the shape.

Proposed on 2026-12-12, with T-0607 and T-0608.

## Where the code is

| Where | |
|---|---|
| `crates/dz_driver/tests/feature_matrix/` | the checking-level matrix to model it on |
| `tests/run/` and its runner in `crates/dz/tests/run.rs` | how programs are built, run and compared today |
