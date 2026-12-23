---
id: T-0955
title: A two-dimensional C array parameter generates C that does not compile
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-23
---

From the audit of 2026-12-23, B4: **high**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). A parameter that is an array of arrays is passed as the pointer C takes,
`float (*)[4]` for `float m[4][4]`. The cast was written as the element's name and a `*`,
`float[4] *`, which is no C. The same was wrong of an array of function pointers, `int (*f[2])(int)`,
of a pointer to an array, `float (*m)[4]`, whose Dazzle array is a struct in C, and of a C++ function
taking either, whose second length was read as a default argument, so the wrapper called it with
none.

## Where the code is

| What | Where |
|---|---|
| a pointer to a type, as C spells it | `crates/dz_cppimport/src/clang.rs`, `pointer_to`, `pointer_spelling` |
| array parameters | the same file, `array_parameter`; a pointer to an array, `mismatched_spelling` |
| lengths told from a default argument | the same file, `lengths_written` |
| tests | `tests/run/foreign_grids` |
