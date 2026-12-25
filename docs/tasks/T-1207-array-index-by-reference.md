---
id: T-1207
title: An array takes no `&i32` as its index, though a `List` does
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-24
---

Found by the audit of valid programs, 2026-12-24 (VS-08). `for i in &order { xs[i] }` was `DZ0501` for an array, a slice
and a pointer, and worked for a `List`.

**Done** (2026-12-24). The index of what the language indexes itself is read through a reference, as an operator's
operand is (D-0132), and so are a range's ends, which were already.

## Where the code is

| What | Where |
|---|---|
| the index | `crates/dz_check/src/check/exprs.rs`, `ExprKind::Index` |
| the read | `crates/dz_check/src/check/operators.rs`, `read_operand` |

Tests: `tests/run/index_by_reference`; `tests/errors/index_by_reference_refused`.
