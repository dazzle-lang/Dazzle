---
id: T-1247
title: Four messages and nine explanations cited decisions as sections the spec no longer has
milestone: M22
status: done
kind: bug
area: diagnostics
filed: 2026-12-25
---

The tools audit of 2026-12-25 (WT-18). `(spec §9.4, §18.61)`, `(spec §8.5, §18.29)` and `(spec §18.27)`: §18 is `docs/decisions/` now, and the other messages cite `D-NNNN`.

## Where the code is

| What | Where |
|---|---|
| the messages | `crates/dz_parse/src/stmt.rs`, `crates/dz_check/src/lower_type.rs`, `crates/dz_check/src/check/conformance.rs`, `overloads.rs` |
| what `dz explain` says | `crates/dz_diag/explain/*.md` |

**Done** (2026-12-25). Each cites its decision, as D-0027. Comments in the code keep the old numbers, which `CLAUDE.md` explains.

Tests: no program of `tests/errors` may be told of a `§18.` (nor of an `{unknown}`), `crates/dz_driver/tests/errors.rs`; no explanation cites one, `crates/dz_driver/tests/explain.rs`.
