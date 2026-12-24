---
id: T-1133
title: A `^cstr` casts to another pointer in `unsafe`
milestone: M22
status: done
kind: feature
area: checker
filed: 2026-12-24
---

From [GAME-38](../audit-game-2026-12-24.md#game-38), answered by the owner on 2026-12-24.

Decided in D-0238: **`^cstr` casts to any other pointer type in `unsafe`**, as the others do between them. Some C libraries give text that the caller frees with a function that takes a `void*`, which could not be written.

## Where the code is

| What | Where |
|---|---|
| the cast allowed | `crates/dz_check/src/check/operators.rs`, `cast`, `(Ty::RawCStr, Ty::Ptr { .. })` |
| the C it is | `crates/dz_c/src/lower/operators.rs`, `cast`, which needed nothing |

**Done** (2026-12-24). `^cstr` is a type of its own, not a `^T`, so the rule for two pointers never saw it.

Tests: `tests/run/cinterop` frees a library's text through its `void *`;
`tests/errors/cstr_cast_to_a_pointer.dz` for what stays refused; a case in `typed/` and in `typeerrors/`.
