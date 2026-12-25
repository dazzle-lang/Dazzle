---
id: T-1212
title: A bare number fixes `T` before the typed arguments are read, and `..T` never says it
milestone: M12
status: done
kind: feature
area: check
filed: 2026-12-24
---

Found by two audits, 2026-12-24 (VS-07, WT-03), and decided by the owner the same day (D-0250). `bigger(n, 0)` with
`n: usize` compiled and `bigger(0, n)` did not: the `0` made `T` an `i32`. And `fn show<T: Format>(xs: ..T)` was "cannot
infer `T`" however it was called.

**Done** (2026-12-24). A call's type parameters are solved from the arguments that have a type first, those given to `..T`
and a closure's written types among them, then from the type wanted of a constructor, and only then from bare
numbers. A union variant's literal is solved the same way.

**No program that compiled changes.** Every argument that made a program compile before agrees with the number's own
default, except one that is read through a reference, `two(0, &n)` with an `i32`: there the reference alone would make
`T` a `&i32`, which no number is, so the number is not made to wait.

`two(0, 1.5)`, two bare numbers of which one is a float, is still the error it was: the default of the first is the type.

## Where the code is

| What | Where |
|---|---|
| a call's arguments read | `crates/dz_check/src/check/generics.rs`, `solve_call` |
| in what order they say what `T` is | the same file, `solve_told` |
| a call with a pack or a tuple's elements | `crates/dz_check/src/check/packs.rs`, `unify_args` |
| a variant's literal | `crates/dz_check/src/check/aggregates.rs`, `infer_variant_args` |

Tests: `tests/run/literal_waits_for_the_typed`; `tests/errors/literal_waits_refused`.
