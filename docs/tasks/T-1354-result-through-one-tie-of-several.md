---
id: T-1354
title: A result through one tie of a view struct ends with what another tie names
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

RV-28 of the audit. Valid code, refused: `Two` with `tie @a = a` and `tie @b = b`, `fn first(&self) -> &i32 in self@a`; `let r = t.first()`, then a kill of what `b` views, is `DZ0413`.
A result through one tie is in what that tie names (§6.7, D-0155).

## Built

A view struct made by a literal, or by a constructor whose parameters say `into`, remembers which views each field was given. A field read out of it, and a result `in` that field or a tie
of it, is in those alone.

It holds only while the struct is as it was made: a local that is not `mut`, whose type has no field that leads to other views (a list of views or a `&mut` of one can be changed through a
`let`). A `mut` one may have had its fields swapped by a method, and `let u = t` of it copies them, so what is known is dropped as the local is read. Two branches that give different views
drop it too. Everything else is as it was: in any of what the struct views.

## Where the code is

| What | Where |
|---|---|
| what each field was given | `Value::given` in `crates/dz_flow/src/ties/body.rs`; `merge_value` drops it where two differ |
| set | `given_to_fields`, `given_by_ties` in `ties/body/views.rs`, called at `ExprKind::StructLit` (`exprs.rs`) and in `invoke` (`calls.rs`) |
| when it holds | `stays_as_made` in `views.rs` |
| read | `of_field` in `views.rs`, by `through_view_field` there and `field` in `places.rs` |
| the tests | `tests/errors/result_through_one_tie_of_several.dz`, `tests/run/results_through_ties` |
