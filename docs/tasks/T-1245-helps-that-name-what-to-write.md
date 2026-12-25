---
id: T-1245
title: Helps that did not say what to write, or said what cannot be written
milestone: M22
status: done
kind: bug
area: diagnostics
filed: 2026-12-25
---

The tools audit of 2026-12-25 (WT-06, 10, 11, 12, 13, 14, 16).

## Where the code is

| What | Where |
|---|---|
| `x ^= y` | `crates/dz_check/src/check/exprs.rs`, `ExprKind::Deref` |
| `+` on text, a `String` compared with a `&str` | `crates/dz_check/src/check/operator_traits.rs`: `JOINING_TEXT`, `string_beside_text` |
| `Bag.new()` | `crates/dz_check/src/check/paths.rs`: `type_with_a_dot` |
| a write through a `&` a local holds | `crates/dz_check/src/check/places.rs`: `lent_by`, `points_elsewhere`, `read_only_ref_help` |
| `impl Clone` on a union | `crates/dz_check/src/impls.rs` |

**Done** (2026-12-25). Each help names what to write, and each program it leads to was compiled and run.

| Written | Said before | Says now |
|---|---|---|
| `x ^= x >> 3` | `^` dereferences a `^T` | xor in place is `^^=` |
| `a + "b"` | implement `impl Add for String` | `format!("{}{}", a, b)`, or `s += b` |
| `name == "key"` | cast one side | `name.as_str()` |
| `Bag.new()` | it has no constructor | `Bag::new(…)`, which `dz fix` writes |
| `let l = level or return`, then `l.grow()` | bind with `let mut` | `level` is to be declared `let mut level` |
| `at = next`, both `&Node` | get a `&mut Node` | a `(&Node)?` is pointed elsewhere, a `&Node` never |
| `impl Clone for` a union | the struct's C++ copy constructor | a union is cloned as its variant is: implement it for a struct the variant holds |

Tests: `tests/errors`: `habit_joined_and_compared_text`, `habit_xor_assign`, `union_with_a_clone`, `reference_pointed_elsewhere`, `write_through_a_lent_local`;
`crates/dz/tests/fix.rs`: `a_type_with_a_dot_is_given_its_colons`.
