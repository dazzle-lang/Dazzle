---
id: T-0698
title: "A C function's char * result and a C struct's char ** field reach int8_t pointers uncast, which -Werror refuses"
milestone: none
status: done
kind: bug
area: interop
---

A C warning in generated code (invariant 7), which CI's `-Werror` made red on every system
(2026-12-15): raylib's binding 0.2.0 reads `LoadFileText`'s `char *` into a `^mut i8`, C's
`int8_t *`, and `FilePathList.paths[i]`, a `char *` of a `char **` field. A parameter was cast
to the header's spelling (§15.2); a result was flagged for it (`ret_cast`) and the C backend
never read the flag, and a field had no flag at all.

## Done

A direct call of a C function whose result is flagged is cast to Dazzle's type. The importer
records a field's spelling as a parameter's (`Field::c_cast`, through `FieldSig::c_cast`),
and the C output reaches such a field as `*(int8_t **)&s.words`, so it stays a place a write
goes to. `tests/run/cinterop` reads `mini_hey()`'s `char *`, and reads and writes
`MiniWords.words`, a `char **`; with `DZ_CFLAGS=-Werror` it failed before and passes now.

## Where the code is

| What | Where |
|---|---|
| A result's cast | `crates/dz_c/src/lower.rs`, `static_text` |
| A field's | `crates/dz_c/src/lower.rs`, `field`, beside a C array's; `crates/dz_cppimport/src/clang.rs`, where a `Field` is made; `crates/dz_check/src/lib.rs`, `FieldSig::c_cast` |
| Which C types differ | `crates/dz_cppimport/src/clang.rs`, `mismatched_spelling` |
| The test | `tests/run/cinterop`: `mini_hey`, `MiniWords` |
