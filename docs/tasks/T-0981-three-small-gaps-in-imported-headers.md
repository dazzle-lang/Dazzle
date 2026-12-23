---
id: T-0981
title: Three small gaps in imported headers
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-23
---

From the audit of 2026-12-23, B26 and B27 and B28: **low**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

An unnamed bit-field listed, a class with member initialisers and no constructor refused, and a C++ `int (&a)[4]` parameter said to wait for a task that is done.

**Done** (2026-12-23).

- An unnamed bit-field, `unsigned : 3;`, is room between two others, and is not listed.
- A C++ class whose members have initialisers, and that declares no constructor, has the one C++
  gives it: `pp::V3()` (§15.2). Only a class that a literal cannot make had it.
- `int (&a)[4]` is taken by `&mut [4]i32`. So are `long&` and `char&`, which generated a wrapper that
  did not compile: the C++ type was written as Dazzle's.

## Where the code is

| What | Where |
|---|---|
| fields | `crates/dz_cppimport/src/clang.rs`, `collect_fields` |
| the default constructor | the same file, `record` |
| a reference to another type than Dazzle's | the same file, `mismatched_reference`; the wrapper, `crates/dz_c/src/wrap.rs`, `param` |
| tests | `tests/run/foreign_nested`, `tests/run/foreign_grids`; `crates/dz_cppimport/tests/import.rs`, `an_unnamed_bit_field_is_no_field` |
