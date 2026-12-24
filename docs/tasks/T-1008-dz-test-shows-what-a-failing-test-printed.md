---
id: T-1008
title: dz test shows what a failing test printed
milestone: none
status: done
kind: feature
area: cli
filed: 2026-12-24
---

GAME-09 of `docs/audit-game-2026-12-24.md`. Only the panic was shown. `--format=json` had both.

## Where the code is

| What | Where |
|---|---|
| the report | `crates/dz/src/main.rs`, `cmd_harness` |

**Done** (2026-12-24): its standard output, under its FAIL line and before its standard error. A test that passes
stays quiet. The two streams are read apart, so a test that writes to both is not shown in the order it wrote.
Test: `a_failing_test_shows_what_it_printed` in `crates/dz/tests/run.rs`.
