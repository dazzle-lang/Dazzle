---
id: T-1100
title: `c::Event::size` was refused, and `P::size()` not explained
milestone: none
status: done
kind: bug
area: checker
filed: 2026-12-24
---

GAME-39 of `docs/audit-game-2026-12-24.md`. Two things.

- `c::Event::size` is right by §5.5, every type answers, and was refused with a help about constructors: a
  query was looked for only in a path of two segments. Any path to a type has them now.
- `P::size()` and `c::Event::size()` were "has no member `size`", and `i32::size()` "`usize` is not
  callable". All three are DZ0503 now, saying that it is a value, `P::size` or `sizeof(P)`, with a certain
  fix. A function of the type's own by that name, or a trait's, is still what a call means.

Tests: `a_type_of_another_module_answers_its_queries`, `a_type_query_called_is_told_it_is_a_value`.

## Where the code is

| What | Where |
|---|---|
| A path read as a query | `path_expr` in `crates/dz_check/src/check/paths.rs`, `path_type_query` in `generics.rs` beside it |
| A query called | `trait_fn_call` in `crates/dz_check/src/check/trait_calls.rs` |
| The tests | `crates/dz_driver/tests/opened.rs`, `crates/dz/tests/fix.rs` |
