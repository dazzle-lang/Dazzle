---
id: T-1093
title: A `loop` that never ends, last in a function, gives C a `return` that is not there
milestone: none
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

GAME-31 of `docs/audit-game-2026-12-24.md`. A `!-> void` function ending in a `loop` no `break` leaves was
marked `noreturn` and still had `return true` after the loop, which gcc and clang warn about.

Its neighbours were worse. With the loop inside a block, an `if`, an `if let`, a `switch` or `#profile`, a
function that promises a value, `-> i32` or `-> T?`, had a bare `return;` after it, which gcc 14 and clang
refuse and `cl` warns of: valid programs that did not build.

The two places where a body ends now ask the same question, `end_of_body`: a `!-> void` body succeeds there,
unless its last statement never ends; any other body is not reached there, as the checker proved, and C is
told so. 369 functions, such loops in different places with each kind of result, build under clang, gcc and
`cl`, debug and release, with no warning from the flags `dz` passes; so does the test with `-Werror` and `/WX`.

## Where the code is

| What | Where |
|---|---|
| The end of the body | `end_of_body` in `crates/dz_c/src/lower/scopes.rs` |
| Whether a statement never ends, and a function | `never_ends`, `never_returns` in `crates/dz_c/src/lower.rs` |
| The test | `tests/run/endless_loops` |
