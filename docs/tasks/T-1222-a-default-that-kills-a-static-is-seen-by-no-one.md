---
id: T-1222
title: What a default kills in a static is seen by none of the code that runs it
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-24
---

**Critical.** Found by the audit of ownership and memory of 2026-12-24 (MO-06). `struct Unit { pub id: i32 =
next_id() }`, where `next_id` clears a `#[thread_local]` list, was run by `Unit{}`, `let u: Unit`, `take`, a
generic's `let x: T` and `resize` with nothing told of the kill, so a reference into the list read freed
memory. The same for a parameter's default, a trait method's among them.

**Done** (2026-12-25), as the owner decided it (D-0270): a default kills no static, `DZ0442`. A constructor that
can be called with no arguments had the same hole, found on the way: `let x: T` runs it as it runs a field's
default, and a clause on it is read by no caller, so it is held to the same rule.

Only a `#[thread_local]` static got there: a field's default may not touch a plain one (`DZ0592`).

Tests: `tests/errors/default_of_a_field_kills_a_static.dz`, `default_constructor_kills_a_static.dz` and
`default_of_a_trait_method_kills_a_static.dz`, each accepted before; `default_that_kills_no_static.dz`, what
is still allowed; and `dz explain DZ0442`.

## Where the code is

| What | Where |
|---|---|
| the rule | `crates/dz_flow/src/ties/report.rs`, `runs_as_default`, `report_default_kills` |
| a parameter's default as a body | `crates/dz_check/src/lift.rs`, `default_values`; `crates/dz_flow/src/lib.rs`, `check_body` |
| the constructor `let x: T` runs | `crates/dz_check/src/check/function.rs`, `default_ctor` |
