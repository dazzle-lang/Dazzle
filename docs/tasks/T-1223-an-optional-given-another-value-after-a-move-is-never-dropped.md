---
id: T-1223
title: An optional a value was taken out of, then given another, is never dropped
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

**High.** Found by the audit of ownership and memory of 2026-12-24 (MO-11). After `let first = held or
make()`, `held = make()` stored a value whose `drop` never ran, so what it owned leaked. The same after `if
let`, a call that took it, for a field, a tuple's part and a parameter, and for `held = held or make()`.

A local that may be moved out of has a flag that says whether it is there. An assignment sets it, except a
`T` stored into a `T?`, whose payload is written in place: that branch did not.

**Done** (2026-12-25): it sets the flag, and drops the old value by its parts' flags, as the other branch does.

Tests: eleven cases in `tests/run/drop_ledger` (`again …`), each of which said `WRONG` before.

## Where the code is

| What | Where |
|---|---|
| the assignment | `crates/dz_c/src/lower/assign.rs`, `in_place`, `set_live` |
| the flags | `crates/dz_c/src/lower/scopes.rs`, `flags_under` |
