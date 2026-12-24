---
id: T-1110
title: `construct` takes any value for any place, and stores nothing through a reference
milestone: none
status: done
kind: bug
area: checker
filed: 2026-12-24
---

GAME-52 of `docs/audit-game-2026-12-24.md`: `construct(to, v)`, `to` a `&mut Box<T>`, passed `dz check` and
failed in the C compiler.

`let to = p or return` makes a reference of a pointer, and `to[0]` is not how one is read. **A reference is
accepted**: it names its referent's storage, as `at = v` writes the `T` an `at: &mut T` refers to (§5.2) and as
`move_out` was already typed (D-0141). `destroy` and `move_out` are given the referent in the same way.

Behind it, the value was never held to the place's type at all:

| | Before | Now |
|---|---|---|
| a `&str`, a number, in a `^mut String`'s place | the C compiler refused the C | `DZ0501` |
| an `i32` or `7.5` in an `i64`'s place | converted by C, unsaid | `DZ0501` |
| `7` or `none` in an `i32?`'s place | refused, by C or as a `none` with no type | built |
| `construct(p, v)`, `p` a `^mut T` | "declare it as `let mut p`" | `DZ0501`, "`construct(p[0], …)`" |

`std` names every place it constructs in by an index or `^`, so its C is as it was.

**Left as it is.** After `destroy(at)` or `move_out(at)` through a reference, `construct(at, …)` is refused, as
`at` was just killed (`DZ0413`). Through a pointer it is written, `destroy(p[0])`. T-1135 allows it since, of a parameter.

## Where the code is

| What | Where |
|---|---|
| The storage named, and the value held to it | `storage`, `stored_in_a_pointer` and the builtin calls in `crates/dz_check/src/check/calls.rs` |
| The value stored as the place's type | `builtin` in `crates/dz_c/src/lower/builtins.rs` |
| The tests | `tests/run/construct_through_a_reference`, `tests/errors/construct_held_to_its_place.dz` |
