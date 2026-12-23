---
id: T-0928
title: One mistake gives more than one error in five places
milestone: M3
status: done
kind: bug
area: checker
filed: 2026-12-23
---

Invariant 6 is one diagnostic per mistake. Each of these gives two or three, found 2026-12-23 while
fixing the audit bugs:

| Source | Codes |
|---|---|
| `t^ += 1`, `t` an `i32` | DZ0518, DZ0507 |
| `static LIST: List<Item> = List()` | DZ0534, DZ0501 |
| `Player.x = 3`, `Player` a type | DZ0503, DZ0507 |
| `self.v = v` in a function with no `self` | DZ0301, DZ0507 |
| `f(*a)`, Rust and C for `f(a^)` | DZ0203, DZ0201, and one for each statement after it, since the parser loses the block |

The first four are an assignment, or a type, checked again after its target was reported: a target typed
`Error` should pass in silence. The last is the parser: `*` where an expression starts could be read as
a dereference, reported once with the fix, as other languages' spellings are.

Done when each gives one error, with a case in `tests/errors/`.

## Done (2026-12-23)

A target typed `Error` is not asked whether it may be written (`StmtKind::Assign` in `stmts.rs`, `&mut` in
`exprs.rs`), and `expect` in `coerce.rs` says nothing of a type that mentions the error type. `*p` is
read by `parse_c_deref` in `dz_parse/src/expr.rs`: one error, and a fix to offer, `p^`, which `dz fix`
does not apply by itself, since a reference wants no `^`. Tests: `tests/errors/failed_target_once.dz`,
`type_assigned_to.dz`, `habit_star_deref.dz`.
