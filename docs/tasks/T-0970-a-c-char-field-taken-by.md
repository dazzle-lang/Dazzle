---
id: T-0970
title: A C `char` field taken by reference gives C compiler warnings
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

From the audit of 2026-12-23, B14: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). A field whose C type is another than Dazzle's for the same number, `char` for
`int8_t`, `long` and `long long` for `int32_t` or `int64_t`, is read and written through its address
as Dazzle's, as a pointer field of such a type already was. `println!("{}", p.a)` passed a `char*`
where an `int8_t*` goes, which every C compiler warns of, and gcc 14 refuses for `long`.

## Where the code is

| What | Where |
|---|---|
| which C numbers are another type | `crates/dz_cppimport/src/clang.rs`, `mismatched`, `collect_fields` |
| the field read as Dazzle's type | `crates/dz_c/src/lower.rs`, `field_of`, `c_cast` |
| tests | `tests/run/foreign_grids` |
