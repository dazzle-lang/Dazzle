---
id: T-1514
title: A literal of a type with no fields is accepted and does not build
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

`Side{}` of an enum, and the same of a union, a trait, a type parameter or a number, passed `dz check`, and the build then failed with `DZ0801`, which says to report it. `struct_literal` gave up without a word where the type
has no field list, and a trait has one. Found by `tools/fuzz_mutate.py --unsafe`, seed 95614. Each is `DZ0501` now, with what to write instead.

## Where the code is

| What | Where |
|---|---|
| `struct_literal`, `refuse_no_fields` | `crates/dz_check/src/check/aggregates.rs` |
| the test | `tests/errors/literal_of_a_type_without_fields.dz` |
