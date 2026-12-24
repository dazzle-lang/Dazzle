---
id: T-1092
title: `return g()` is not held to the function's type when `g` may fail
milestone: none
status: done
kind: bug
area: checker
filed: 2026-12-24
---

Found with T-1090. In a function that is `!-> T`, `return g()` passes on what `g` gives, its failure or its
value (T-0344). The checker asked only that the function may fail, never that `g`'s value is a `T`:

| `g` | The function | What happened |
|---|---|---|
| `!-> i32` | `!-> void`, `!-> String` | the C compiler refused the C |
| `!-> void` | `!-> Loud` | the caller was given whatever was in memory, and dropped it |
| `!-> i32` | `!-> i64` | converted by C, though Dazzle has no implicit conversion (§5.1) |
| `!-> i32` | `!-> i32?` | the C compiler refused the C; it is valid, as `return 1` is there |

The first three are `DZ0501`, and the last is built.

## Where the code is

| What | Where |
|---|---|
| `return`, held to the function's type | `ExprKind::Return` in `crates/dz_check/src/check/exprs.rs` |
| The value passed on, as the function's type | `return_passed` in `crates/dz_c/src/lower/returns.rs` |
| The tests | `tests/errors/passed_on_as_another_type.dz`, `tests/run/fallible_returns` |
