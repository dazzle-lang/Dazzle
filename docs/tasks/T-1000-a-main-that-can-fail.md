---
id: T-1000
title: A main that can fail passes dz check and fails in the C compiler
milestone: none
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

GAME-01 of `docs/audit-game-2026-12-24.md`. The end of the C's `main` called the program's `main` as one that
returns nothing. A `main` that can fail returns a result and takes the place its error goes, so no C compiler
took it. One with arguments or type parameters failed there too, and the value of `main() -> i32` was ignored.

## Where the code is

| What | Where |
|---|---|
| what `main` may be | `crates/dz_check/src/lib.rs`, `check_main` |
| the end of C's `main` | `crates/dz_c/src/lib.rs`, `run_main` |
| what a failure ends with | `crates/dz_project/src/std/core/main_failed.dz` |
| the message on standard error | `crates/dz_c/src/runtime.rs`, `dz_native_write_main_error` |

**Done** (2026-12-24). It runs as D-0210 says, an open decision, since the spec said nothing: the error and where
it was made go to standard error and the exit code is 1. The forms that never worked are `DZ0546`. In a
windowed program the message is shown as a panic's is.

Tests: `tests/run/fallible_main`, `a_main_that_fails_says_so_and_exits_with_1`, `a_library_s_main_cannot_fail`,
`tests/errors/main_*.dz`. By hand, a failing one with clang, gcc, `cl` and the bundled TCC, with `--release`,
`--track-memory` and `--profile`.

**Not covered**: a windowed program's message box, and the web.
