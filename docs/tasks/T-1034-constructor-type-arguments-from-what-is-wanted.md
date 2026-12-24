---
id: T-1034
title: A constructor's type arguments come from the type wanted of it
milestone: M12
status: done
kind: feature
area: checker
filed: 2026-12-24
---

D-0193: `let xs: List<i32> = List()`, and wherever else a type is wanted.

## Where the code is

| What | Where |
|---|---|
| the type wanted, handed to the constructor | `crates/dz_check/src/check/calls.rs`, `ctor_call` |
| which of the arguments and it says a parameter | `crates/dz_check/src/check/generics.rs`, `solve_call` |

**Done** (2026-12-24). A parameter is read off the arguments that have a type, then off the type wanted,
then off the literals. An argument that is itself such a constructor, `replace(&mut xs, List())`, waits
for the others.

Not covered:

- A generic function's own type arguments from the type wanted, `let xs: List<i32> = make()` with
  `fn make<T>() -> List<T>`, are written as before: D-0193 is about constructors.
- An array literal given to a `List<List<i32>>`, `[List(), List()]`: its elements are not told what is
  wanted of them, as `[none, 7]` for a `List<i32?>` is not.

Tests: `tests/run/ctor_wanted` on tcc, clang, gcc and cl, `made_where_wanted` in
`tests/workspace/typed/`, `constructors_with_nothing_wanted` in `typeerrors/`.
