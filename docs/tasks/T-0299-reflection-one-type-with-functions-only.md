---
id: T-0299
title: Reflection is one Type with functions only, and a generic can be named by itself
milestone: M11
status: done
kind: feature
area: std
---

[D-0128](../decisions/D-0128-reflection-one-type-asked-by-calling.md), r168, spec §13. The
`json` benchmark told a list apart by its name string; reflection is now one `Type` with
functions only, `typeof<T>()`, `typeof<List>()` for a generic itself, and `count`/`element`
for an array, a slice or a `List`. Done 2026-11-29; `docs/log/m10-m11.md` says what was built.

## Where the code is

| What | Where |
|---|---|
| `Type`, `FieldInfo`, `VariantInfo`, the private row the table holds | `crates/dz_project/src/std/reflect/`, listed in `STD_SOURCES` (`crates/dz_project/src/lib.rs`) |
| `typeof` and `std`'s own `dz_type_row` | `crates/dz_resolve/src/lib.rs` (`BUILTIN_FNS`, `STD_BUILTIN_FNS`), `crates/dz_check/src/check.rs` (`typeof_call`, `open_generic`) |
| the HIR node | `crates/dz_hir/src/lib.rs` (`ExprKind::Reflect`), `dump.rs` |
| what the checkers know of the table | `crates/dz_flow/src/ties/body.rs`, `release.rs` |
| the table, written last | `crates/dz_cpp/src/reflect.rs` |
| tests | `tests/run/reflect`, `tests/run/cinterop`, `tests/workspace/typed` and `typeerrors`, `crates/dz/tests/run.rs` (`type_info_…`), `crates/dz/tests/incremental.rs`, `tests/bench_programs/json` |
