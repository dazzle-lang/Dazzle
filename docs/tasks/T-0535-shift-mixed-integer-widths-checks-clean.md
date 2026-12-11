---
id: T-0535
title: A shift of mixed integer widths checks clean, then the C backend fails
milestone: M3
status: done
kind: bug
area: checker
---

**Done on 2026-12-11.** The user's rule: a shift's count is any integer (spec §11.1, r254).
`x << k` and `x >> k` have `x`'s type whatever integer `k` is, and so do `<<=` and `>>=`,
whose count is no longer held to the target's type; a count that is not an integer is still
DZ0514. The lowering already took the count modulo the width through `unsigned`, which keeps
the low bits of a wider count, so the C needed nothing. `&`, `|` and `^^` of two integer
types were the error type with no diagnostic too; they are now DZ0514 "cannot mix", as `+`
is. Cases: `typed/` `shifts_by_another_width`, `typeerrors/` `shifts_by_a_float`, and a
`widths` line in `tests/run/hazards_arith` (`u8 << u64` by 9 is by 1, as the width says).

Found 2026-12-10, writing `std/memory/shared_arena.dz` for T-0521.

```dazzle
let x: usize = 1
let k: u64 = 3
let y = x << k
```

`dz check` reports nothing. `dz build` then stops with two `DZ0801`s, "the type Error: the C
backend does not build this yet" and "an expression the checker refused", which say the
compiler is at fault and name no line. The checker gives `x << k` the error type and emits
no diagnostic, so the program passes the checker and reaches a backend that cannot build it.
`x + k` with the same operands is `DZ0514` ("`+` cannot mix `usize` and `u64`"), pointing at
the expression.

Before fixing it, settle with the user what the rule is (spec §11 does not say): either a
shift's count must be the left operand's type, as `+` requires, and then this is `DZ0514`
with a help that names the cast; or a count may be any integer, as it is in Rust and C, and
then this should check and build. Spec §11.1 already takes the count modulo the width
(r109), which reads the count as a number apart from the value's type.

Whichever it is, add a `typed/` or `typeerrors/` case (invariant 8) and a `tests/run` line
if the shift is allowed.

## Where the code is

| What | Where |
|---|---|
| `DZ0514`, mixed operands | `crates/dz_diag/src/codes.rs`, `INVALID_OPERANDS` |
| Where the backend names the error type | `crates/dz_c/src/types.rs`, `self.unsupported(format!("the type {other:?}"))` |
| A binary shift's type, and `&` `|` `^^` mixing | `crates/dz_check/src/check.rs`, the `BitAnd | BitOr | BitXor | Shl | Shr` arm of the binary operators |
| `<<=` and `>>=`'s count | `crates/dz_check/src/check.rs`, compound assignment, after `op.is_bitwise()` |
| How a count is lowered, modulo the width | `crates/dz_c/src/lower.rs`, `BinaryOp::Shl | BinaryOp::Shr` in the binary lowering |
