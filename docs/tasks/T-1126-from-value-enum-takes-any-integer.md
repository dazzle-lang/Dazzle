---
id: T-1126
title: `from_value` of an enum takes any integer
milestone: M22
status: done
kind: feature
area: stdlib
filed: 2026-12-24
---

From [GAME-19](../audit-game-2026-12-24.md#game-19), answered by the owner on 2026-12-24.

Decided in D-0231: **`E::from_value(n)` takes a value of any integer type**, so a `u8` read from a file needs no cast. One that is out of the enum's range is `none`, as one that names no value is. Changes D-0130, whose `i64` generic code relies on: `fn parse<E: Enum>(n: i64)` goes on working.

## Where the code is

| What | Where |
|---|---|
| Its declaration | `crates/dz_project/src/std/core/enum.dz` |
| The type of what it is given | `enum_number` in `crates/dz_check/src/check/trait_calls.rs` |
| The C of it, one function per enum and signedness | `enum_fn` in `crates/dz_c/src/glue.rs`, called from `crates/dz_c/src/lower/calls.rs` |

**Done** (2026-12-24): `fn from_value<N: Integer>(value: N) -> Self?`. The C has a function that takes
an `int64_t` and one that takes a `uint64_t`, each written where it is called, and the value goes to the
one of its own signedness, so it is never converted to a type that cannot hold it. Each tests only the
variants its type can hold: a `u64` is not compared with a variant of -1. One function on `int64_t`
would have found `u64::MAX` in an enum with a -1.

What was given to the `i64` goes on working, which the bound alone would have refused: a reference
to a number (`for &n in numbers`) is read, and a literal is an `i64` and not the `i32` it is alone,
so `from_value(5_000_000_000)` is `none`. The checker writes the call's type argument from what it
is given, `enum_number` in `crates/dz_check/src/check/trait_calls.rs`.

An enum's value past `i64`'s range, or `i64::MIN`, was written in C as a plain decimal number, which
gcc warns about; `enum_value` in `glue.rs` writes `UINT64_C(…)` and `INT64_MIN` now.

Tests: `tests/run/enum_integers`, `tests/errors/from_value_of_no_integer.dz`.
