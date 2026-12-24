---
id: T-1122
title: `[]` where a slice is wanted is an empty slice
milestone: M22
status: done
kind: feature
area: checker
filed: 2026-12-24
---

From [GAME-53](../audit-game-2026-12-24.md#game-53), answered by the owner on 2026-12-24.

Decided in D-0228: **`[]` is an empty slice where a slice is wanted**, `return []` from a function that gives a `&[]T` included. It borrows nothing, so it may leave the function.

## Built

The checker gives `[]` the slice's type itself, where a slice, a `const` one or an optional of either is wanted, in place of an array of none that converts to it. The ties walk then finds a value that views nothing, and the C is the one an empty variadic call already had, `{NULL, 0}`. `&[]` is left as it was, a reference to an array.

## Where the code is

| What | Where |
|---|---|
| the literal's type | `array_literal` in `crates/dz_check/src/check/aggregates.rs`, `ExprKind::Ref` in `exprs.rs` |
| the C | `ExprKind::ArrayLit` in `crates/dz_c/src/lower/exprs.rs` |
| the tests | `tests/run/empty_slice`, `tests/errors/empty_slice.dz` |
