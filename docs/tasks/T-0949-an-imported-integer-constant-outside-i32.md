---
id: T-0949
title: An imported integer constant outside `i32` silently gives a wrong number
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-23
---

From the audit of 2026-12-23, B1: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). An imported integer constant is a literal of its value everywhere a literal
may stand (§15.2, D-0038). It kept the type `{integer}` whatever its context wanted, so it became
an `i32` once checking was done, and the C cut it to one.

- It takes the type wanted, a float where a float is, and is `DZ0502` where it does not fit one, an
  `i32` with nothing to type it included. On either side of an operator, in an array, an `if`'s arm,
  an optional, a range and `-x`, and as the first use of a binding types it (§2.5).
- It is a constant where one is asked for: an array's length, a `const`'s value, a divisor of zero
  and a `switch` label already taken were not seen.
- `as` converts it whole.
- The importer read an unsigned value past an `i64` as negative (`1ULL << 63`), and `-1u` and
  `-0x80000000` as negative, which in C are 4294967295 and 2147483648.
- One past an `i32` is written in the C as its value, not by name: MSVC warns of `-1u` and reads an
  enumerator past an `int` as an `int`.

Found beside it, and older: a local named as a constant was judged by the constant's value, so `7 / N` of a
parameter `N` was refused as a division by zero beside a `const N = 0`. A body asks its own names first.

A float macro takes the type wanted too (`c::RATIO * x` with an `f32`), which was an `f64`.

## Where the code is

| What | Where |
|---|---|
| a constant named: its type, and its range | `crates/dz_check/src/check/paths.rs`, `path_expr`, `SymbolKind::Const` |
| what counts as a number written out | `crates/dz_check/src/check/literals.rs`: `foreign_int`, `literals_only`, `literal_shaped`, `wide_operand` |
| past an `i32` with nothing to type it; a shift too wide | `crates/dz_check/src/build.rs`, `untyped_past_default`, `shifts_past_width` |
| folding: lengths, labels, `const`s | `crates/dz_check/src/lib.rs`, `fold_int`, `const_value_type` |
| the value read from the header | `crates/dz_cppimport/src/clang.rs`, `number`, `evaluate`; as C text, `ConstValue::c_literal` in `lib.rs` |
| the C written | `crates/dz_c/src/lower.rs`, `ExprKind::Const` and `ExprKind::Cast` in `expr_value` |
| a local of a constant's name | `crates/dz_check/src/check.rs`, `const_int` |
| tests | `tests/run/foreign_numbers`, `shadow_names`; `crates/dz/tests/run.rs`, `an_imported_constant_that_does_not_fit_is_refused_as_a_literal` |
