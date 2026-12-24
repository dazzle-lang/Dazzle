---
id: T-0993
title: Self:: does not reach the type's own functions, constants and variants
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-24
---

Inside a type, `Self::new()` is refused with `DZ0505`, "`Node` has no compile-time query `new`", where
`Node::new()` is taken. `Self` is the type it is written in, everywhere (§7.6, r351), and §7.3 says such a
function is called through the type. Only a trait's functions were looked up under `Self`. A type's
constants, `Self::MAX`, an enum's variants, `Self::Left`, and a union's are refused the same way.

## Where the code is

| What | Where |
|---|---|
| what a path's head names | `crates/dz_check/src/check/paths.rs`, `path_head` |
| `Type::query` | `crates/dz_check/src/check/generics.rs`, `path_type_query` |
| `Self::zero()` of a trait | `crates/dz_check/src/check/trait_calls.rs`, `trait_fn_call` |
| the type's own function | `crates/dz_check/src/check/trait_calls.rs`, `associated_call` |
| that a member exists | `crates/dz_resolve/src/walk.rs`, `path` |

**Done** (2026-12-24, r365). `Self` leads where the type's own name would, with the type arguments it
has where it is written. A name the type does not have is `DZ0305`. Tests: `tests/run/self_members`,
`tests/errors/self_members_missing.dz`.
