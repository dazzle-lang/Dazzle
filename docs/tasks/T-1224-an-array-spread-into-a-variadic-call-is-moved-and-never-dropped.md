---
id: T-1224
title: An array spread into a variadic call is moved, and nothing drops it
milestone: M22
status: done
kind: bug
area: check
filed: 2026-12-24
---

**High.** Found by the audit of ownership and memory of 2026-12-24 (MO-05). `show(..names)` of a `[2]String` took
the array by value, so `names` could not be used after it, and since the function sees a slice, which owns
nothing, its elements were never dropped. Section 7.2 says that `..xs` passes "an existing slice or array,
passed as it is".

**Done** (2026-12-25): a place holding an array is passed as `..names[..]` is, which was right: the function views
it, and its owner has it still. So an array in a list or behind a reference is spread too, where it was
`DZ0402`. An array nothing holds, `..[a, b]`, is the statement's, as it was.

Tests: ten cases in `tests/run/drop_ledger` (`spread …`). Before, six were refused, and `spread param`, `spread
field` and the others leaked. `tests/errors/spread_array_outlives.dz`: the view is held to what it views.

## Where the code is

| What | Where |
|---|---|
| `..xs` in a call | `crates/dz_check/src/check/args.rs`, `lent_array` |
