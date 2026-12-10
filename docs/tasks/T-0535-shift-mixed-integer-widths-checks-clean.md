---
id: T-0535
title: A shift of mixed integer widths checks clean, then the C backend fails
milestone: M3
status: open
kind: bug
area: checker
---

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
