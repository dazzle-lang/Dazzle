---
id: T-1185
title: A C typedef of a number has `MAX` and `MIN`
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

The audit of 2026-12-24 (CT-08): `c::glong::MAX` was `DZ0305`, "a type and has no members". D-0239 says a typedef of a number is
the type itself, and D-0230 gives every integer type `MAX` and `MIN`, so a program could not write a `long`'s limit on its target.

## Where the code is

| What | Where |
|---|---|
| the resolver leaves the name for the checker | `crates/dz_resolve/src/walk.rs`, `check_members` |
| `MAX`, `MIN`, `size` | `crates/dz_check/src/check/generics.rs`, `path_type_query` |
| a constant's value, an array's length | `crates/dz_check/src/constants.rs`, `limit_named` |
| a trait's function with no `self` | `crates/dz_check/src/check/trait_calls.rs`, `trait_fn_call` |

**Done** (2026-12-24), for all a built-in type's own name answers: the limits, the queries of §5.5, and a trait's function with no
`self`, in a body and in a constant.

Tests: `tests/run/c_members`, `named_numbers`; `tests/run/c_members.rs`, `a_named_c_number_answers_what_the_number_does`.
