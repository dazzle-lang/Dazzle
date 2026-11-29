---
id: T-0066
title: Parseable test and bench output
milestone: M20
status: done
kind: feature
area: llm-tooling
where: `crates/dz/src/main.rs`, `cmd_harness`
---

**Done, 2026-11-28**: `dz test` and `dz bench` take `--format=json` (`tests` or
`benchmarks`, `passed`, `failed`; a project that does not build prints its diagnostics as
`dz check --format=json` does), and exit 1 when the project does not build, 2 when what ran
failed.

**Parseable test and bench output.** `dz test` / `dz bench` with `--format=json` (or
TAP), and exit codes that tell a compile error from a failing test.
