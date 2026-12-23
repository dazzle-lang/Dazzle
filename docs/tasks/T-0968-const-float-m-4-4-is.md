---
id: T-0968
title: `const float m[4][4]` is imported as `&mut`
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-23
---

From the audit of 2026-12-23, B12: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23), with T-0955. The `const` of `const float m[4][4]` is its `float`'s, and only the
first array was looked through for it. Every array is now, wherever constness is read: a parameter,
a pointer, a reference, a struct's field (a field `const int k[2][2]` could be written) and a
variable (`extern const float T[2][2]` was a `static` a program could write).

## Where the code is

| What | Where |
|---|---|
| whether anything may be written through a C type | `crates/dz_cppimport/src/clang.rs`, `read_only` |
| tests | `tests/run/foreign_grids`; `crates/dz_cppimport/tests/import.rs`, `const_is_seen_through_every_array` |
