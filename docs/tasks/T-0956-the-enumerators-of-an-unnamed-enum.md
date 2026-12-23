---
id: T-0956
title: The enumerators of an unnamed `enum` are not imported, and nothing says so
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-23
---

From the audit of 2026-12-23, B5: **high**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). An `enum` with no name gives its enumerators to the scope it is in, as a named one
does: a file, a namespace, a C++ class (`Pool::SIZE`), and for one inside a C struct, the file. It
was passed over whole for want of a name, and not listed as left out.

A field whose type is an unnamed `enum` is still left out, and said so: it has no type to name.

## Where the code is

| What | Where |
|---|---|
| enums | `crates/dz_cppimport/src/clang.rs`, `enumeration`; in a C++ class, `nested`; in a C struct, `file_scope_types` |
| tests | `tests/run/foreign_nested` |
