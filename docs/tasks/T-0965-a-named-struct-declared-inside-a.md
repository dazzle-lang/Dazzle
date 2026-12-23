---
id: T-0965
title: A named struct declared inside a C struct is not imported
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-23
---

From the audit of 2026-12-23, B9: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). A struct, union or enum declared inside a C struct is imported under its own name,
as §15.2 says, however deep, and the field that holds it with it. Only a C++ class's were read.

A header is read as C++ first, where `In` of `struct Out { struct In { … } in_; }` is `Out::In`. One
only C++ reads needs that name in its wrappers, and Dazzle's `Out::In` with it. Which a header is, is
known once it has been walked, so one with such a struct that turns out to be C++'s is walked again.

## Where the code is

| What | Where |
|---|---|
| a C struct's inner types | `crates/dz_cppimport/src/clang.rs`, `file_scope_types`, called by `record` |
| C's or C++'s | the same file, `is_cpp_record`, `NESTED_IS_CPP`; the second walk, `parse` |
| a type declared before the struct that defines it inside | the same file, `note_definitions` |
| tests | `tests/run/foreign_nested` |
