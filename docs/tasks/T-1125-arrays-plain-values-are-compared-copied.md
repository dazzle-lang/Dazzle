---
id: T-1125
title: Arrays of plain values are compared and copied, and an integer names its limits
milestone: M22
status: done
kind: feature
area: stdlib
filed: 2026-12-24
---

From [GAME-40](../audit-game-2026-12-24.md#game-40), answered by the owner on 2026-12-24.

Decided in D-0230: **`==` and `!=` compare two arrays of one length whose element type has `==`**, and an array of plain data is copied as any plain value is, a C struct's member included. **Every integer type has `MAX` and `MIN`**, `i32::MAX`, as constants of its own type.

## Where the code is

| What | Where |
|---|---|
| `==` of two arrays | `compare_arrays` in `crates/dz_check/src/check/array_eq.rs`, called from `binary` in `operators.rs` |
| A C array member that is no value (`DZ0707`) | `c_array_not_a_value` in `check/places.rs`, asked in `check/exprs.rs` |
| `i32::MAX` as a value, and in a constant | `path_type_query` in `check/generics.rs`; `int_limit` and `limit_named` in `constants.rs` |
| Its completion | `path_completions` in `crates/dz_lsp/src/ide/complete.rs` |

**Done** (2026-12-24):

- **`==` is written out by the checker as a loop over both arrays**, held by reference, so what
  comes after sees an element's `Eq` as a call, with nothing new in the HIR or a backend. Each
  element is compared by its own operator, so a float's is IEEE's and an array with a NaN is not
  equal to itself; through `T: Eq` it is `Eq`'s, as for a float alone.
- **An array is not `Eq` for a bound.** The decision gives it the operator and does not say; it can
  be allowed later, and would need `Hash` and `Ord` answered with it.
- **A C array member needed no new code in the backend**, which has read one through a pointer to
  Dazzle's array since T-0968: the refusal is what went. `&s.data` lends it as a slice too, so
  T-0019 is done with it. It stays for a packed struct, a C one too, and for one inside a
  member of a packed struct, since a copy through that pointer would be misaligned. `dz bind` still leaves a struct that holds an
  array as it is.
- **`MAX` and `MIN` are for the ten integer types by name**. `T::MAX` of a type parameter is
  `DZ0505`, whose help says who has them, as `f32::MAX`'s does.

Tests: `tests/run/array_compare` (a C header too), `tests/run/integer_limits`,
`tests/errors/{arrays_not_compared,integer_limits_misused}`,
`a_c_array_member_is_copied_unless_its_struct_is_packed`. `tools/fuzz_mix.py` writes array
comparisons.
