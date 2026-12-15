---
id: T-0697
title: "A C function taking char ** generates C that GCC refuses: the import casts one pointer level only"
milestone: none
status: done
kind: bug
area: interop
---

A C error in generated code (invariant 7), found writing raygui's `list_view_ex` (2026-12-15):
`GuiListViewEx(Rectangle, char **text, int count, …)` is imported as taking `^mut ^mut i8`,
and the call passes `int8_t **`, which GCC 14 refuses, `-Wincompatible-pointer-types`. A
`char *` was already cast at the boundary, since `int8_t` is `signed char`, a different C
type from `char` (§15.2); a pointer to one was not, so `char **` and `long **` reached C
uncast.

## Done

`mismatched_spelling` looks through pointer levels: a pointer whose pointee is itself
mismatched is cast too. `tests/run/cinterop` calls `mini_upper_all(char **words, int n)`, which
failed to compile before and passes now.

## Where the code is

| What | Where |
|---|---|
| Which parameters and results are cast | `crates/dz_cppimport/src/clang.rs`, `mismatched_spelling` |
| The test | `tests/run/cinterop`: `mini_upper_all` in `vendor/mini`, its call in `src/main.dz` |
