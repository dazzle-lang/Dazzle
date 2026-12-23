---
id: T-0935
title: On Linux, a header's macros after `__BEGIN_DECLS` are not imported
milestone: M7b
status: done
kind: bug
area: interop
filed: 2026-12-23
---

`c::LC_ALL` of `<locale.h>` was "left out of the import: a macro whose value Dazzle cannot name" on
Linux, which failed CI there (`tests/run/parse_numbers`, T-0866, on `linux` and `sanitizers`).

The importer asks clang what each macro is worth in one parse, `auto __dz_macro_X = (X);`
(`type_macros`, `crates/dz_cppimport/src/clang.rs`). glibc's `cdefs.h` has `#define __BEGIN_DECLS
extern "C" {`, and the brace it leaves open took every macro after it in with it.

## Done (2026-12-23)

A macro whose brackets do not pair, or that names one like that, is no value, and is left out before
clang is asked (`unpaired`).

Test: `a_macro_that_opens_a_brace_takes_none_with_it` (`crates/dz_cppimport/tests/import.rs`), which
fails the same way on every system.
