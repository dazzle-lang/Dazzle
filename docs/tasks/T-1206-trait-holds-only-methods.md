---
id: T-1206
title: A constant in a trait, or in an `impl` of one, is accepted and can never be named
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-24
---

Found by the audit of valid programs, 2026-12-24 (VS-11). `trait T { const N: i32 = 3 }` and `impl T for A { const
N: i32 = 4 }` compiled, and neither `T::N` nor `A::N` named either. §7.6 says a trait names a set of methods and
functions, and that an `impl` holds exactly the trait's methods.

**Done** (2026-12-24). `DZ0533` for whatever else is written in either: a constant, a field, a constructor, a `tie`, and
`virtual` or `override` on a method, all of which were taken in silence in a trait and most in an `impl`. The help
says where each belongs.

## Where the code is

| What | Where |
|---|---|
| the refusal, for both | `crates/dz_check/src/impls.rs`, `refuse_in_trait` |
| a trait's body | `crates/dz_check/src/collect.rs`, `ItemKind::Trait` |

Test: `tests/errors/trait_holds_only_methods`.
