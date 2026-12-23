---
id: T-0840
title: `const B = 5 as i64` passes the check and does not build
milestone: M3
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-47](../audit-2026-12-22.md#aud-47): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Done 2026-12-23 (r340). `const_value_type` (`crates/dz_check/src/lib.rs`) reads the type of an `as`, and
goes through `~`. A constant with no type written whose value is anything else had the error type and no
diagnostic, so whatever used it was DZ0801: once its value is checked and its type known, it is DZ0521
with the type to write (`const_needs_type`, `check/decls.rs`).

Tests: `tests/run/constant_types`, `tests/errors/constant_needs_its_type.dz`.
