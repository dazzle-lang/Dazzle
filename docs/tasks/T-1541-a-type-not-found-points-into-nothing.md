---
id: T-1541
title: A type that is not found is said to point into nothing
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-29
---

`fn frame(&mut self) -> Lnet in self` said that `Lnet` is not found, and then that "the result has type `{unknown}`, which points into
nothing": a second message for one mistake, naming a type that is not the program's. A parameter's `in` and a function type's said the same.

Found by `editor_mode_survives_every_damaged_program`, which cuts each test program at other places as programs are added. It also counted
`DZ0412`, an `own` field with no `drop`, as ownership's, which it is by number, though the types alone say it.

## Where the code is

| What | Where |
|---|---|
| The three that ask | `points_nowhere`'s callers, `crates/dz_check/src/ties.rs` |
| The test | `tests/errors/tie_of_a_type_not_found.dz` |
