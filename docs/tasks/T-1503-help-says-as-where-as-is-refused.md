---
id: T-1503
title: The help for `bool(x)`, `char(n)` and `Self(…)` says to write a cast that is refused
milestone: none
status: done
kind: bug
area: checker
filed: 2026-12-28
---

A type of the language called as a function (`DZ0503`) was answered with "convert with `as`: `x as bool`" whichever type it was. `as` makes no `bool`, no `char` of an `i32`, no `str`, and `x as Self` is
nothing at all. Each now says what does make one: a comparison, `char::from_u32`, `as_str` or `str::from_utf8`, `Self { … }` or a constructor by the type's own name.

## Where the code is

| What | Where |
|---|---|
| the help | `path` in `crates/dz_check/src/check/paths.rs` |
| the test | `tests/errors/builtin_type_as_a_value.dz` |
