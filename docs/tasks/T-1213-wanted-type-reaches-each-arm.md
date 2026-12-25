---
id: T-1213
title: The type wanted of an `if` or `switch` does not reach its arms
milestone: M12
status: done
kind: feature
area: check
filed: 2026-12-24
---

Found by the audit of valid programs, 2026-12-24 (VS-10), and decided by the owner the same day (D-0251). `let c: &Shape =
if k { &square } else { &circle }` was "this `if`'s arms disagree", with a help that said to write the type that was
written.

**Done** (2026-12-24). Where a type is wanted of an `if` or a `switch` that gives a value, and its arms do not agree on one
that becomes it, each arm converts to it as a `let` of it converts its value: a trait's object, a base, a `Box` or an `Rc`
of one, a slice, an optional, a closure's function type. One that does not is an error at that arm. It reaches a
`return`, an argument, a field, an assignment and nested ones, since each already says what it wants.

**No program that compiled changes**: arms that agree and fit are left as they were, and what holds the value converts it.

**Ownership.** An arm's array becomes a slice in the arm, so one made there is refused as `let s: &[]i32 = mk()` is, in an
argument too, where `f(mk())` is not. A `&make()` in an arm lives to the end of the block around the `if`, as it did
(T-0767). A view from either arm is tied to both, and what one arm moves is moved there alone. Checked with
AddressSanitizer, with regions and without.

The help with nothing wanted now says to write the type or to convert the arm.

## Where the code is

| What | Where |
|---|---|
| the arms joined, or each converted | `crates/dz_check/src/check/stmts.rs`, `join_arms`, `ArmEnd` |
| an `if`; a `switch`; one on a C union's tag | `check/exprs.rs`; `check/patterns.rs`; `check/tagged.rs` |
| the C, which gave each arm's value to its place already | `crates/dz_c/src/lower/into.rs`, `put` |

Tests: `tests/run/arms_take_the_wanted_type`; `tests/errors/{arms_take_the_wanted_type_refused,arm_views_outlive}`.
