---
id: T-0702
title: "A none for a C function pointer, and a Dazzle function for one with a char * in its signature, reach the generated C undeclared and uncast"
milestone: none
status: done
kind: bug
area: codegen
---

Two C errors in generated code (invariant 7), found writing the raylib binding's file
callbacks (2026-12-15):

- `native::SetLoadFileTextCallback(none)` called `dz_none__opt_fn1_cstr_p_i8()`, which no file
  defined. A file's type section holds the types its text names (T-0348), and the helper is
  written with its type's definition, but `dz_none__X` is one identifier, so a `none` handed
  straight to a C parameter named its type nowhere else in the file.
- A Dazzle function returning `^mut i8`, raylib's `LoadFileTextCallback`, is an `int8_t
  *(*)(const char *)`, which C counts another type than `char *(*)(const char *)`. The import
  cast a `char *` and a pointer to one at the boundary (T-0697, T-0698), not a function
  pointer whose signature has one.

## Done

Naming `dz_none__X` names `X` for the file's type section. The importer reads a parameter's,
result's or field's type through its typedef, and flags a function pointer whose result or
parameters are flagged, so the call casts it to the header's spelling, `(LoadFileTextCallback)`.
`tests/run/cinterop` hands `mini_name_with` a Dazzle function returning a `char *` and a
`none`; with `DZ_CFLAGS=-Werror` it failed with both errors before and passes now.

## Where the code is

| What | Where |
|---|---|
| A file's types | `crates/dz_c/src/types.rs`, `TypeDeps::key` |
| Which C types differ | `crates/dz_cppimport/src/clang.rs`, `mismatched_spelling` |
| The test | `tests/run/cinterop`: `MiniNamer`, `mini_name_with` |
