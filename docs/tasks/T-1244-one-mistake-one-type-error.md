---
id: T-1244
title: One mistake in the types was an error at each use, or an error about `{unknown}`
milestone: M22
status: done
kind: bug
area: diagnostics
filed: 2026-12-25
---

The tools audit of 2026-12-25 (WT-15, 23, 27, 39).

## Where the code is

| What | Where |
|---|---|
| a write to what is not `mut`, once for each variable | `crates/dz_check/src/check/places.rs`: `not_writable`, `require_mutable_receiver`, `describe_place` |
| an assignment to what a call gives | `crates/dz_check/src/check/stmts.rs`, `StmtKind::Assign`; `places.rs`, `require_mutable` |
| a text among numbers for one `T` | `crates/dz_check/src/check/generics.rs`: `solve_call` |
| `{unknown}` | `overloads.rs`, `pick_overload`; `or_clause.rs`; `crates/dz_check/src/ties.rs`, `field` |

**Done** (2026-12-25).

- **A write to what is not declared to be written** was an error at each write: 24 for one `mut` left out of `&mut self`. It is one for each variable, parameter or
  `self`, at the first, since the help names the one place that mends them all. Another variable of the same name is another error. A call of a `&mut self`
  method gives the help an assignment gives: it said "bind with `let mut`, or take `&mut` here" for `self` in a `&self` method, where neither can be written.
- **`m.get_or_insert(k, 0) += 1`** said also that `i32` lacks `AddAssign<{integer}>`. It is one error, and says to give the `&mut` a name first.
- **A text among numbers**, `max(most, v.depth())` with a `&str` in `most`, was `DZ0517`, "`T` is not a `view` parameter", of a `T` that no line of the program has.
  It is `DZ0501`, `expected i32, found &str`. Where every argument is a view it is still `DZ0517`.
- **`{unknown}`**: what has no type was reported where it is written, so an overload, a tie path and an `or return` say nothing more of it.
- `cannot compare i32 with &str` no longer says to cast one side, which is said of two numbers alone.

The audit's mutants (seeds 7 and 1, 14 of each kind):

| Left out | Errors before | Now |
|---|---|---|
| a `mut` of `let mut` | 1 to 8 | 1 |
| a `mut` of `&mut self` | 1 to 13 | 1 to 3, one for each method that calls it |
| `let` | 1 to 11 | 1, twice 2, once 3 (T-1243) |

Tests: `tests/errors`: `read_only_said_once`, `assign_to_what_a_call_gives`, `one_unknown_is_one_error`, `text_among_numbers`.
