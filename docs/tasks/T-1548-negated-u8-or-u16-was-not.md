---
id: T-1548
title: A negated u8 or u16 was not wrapped
milestone: M12
status: done
kind: bug
area: codegen
filed: 2026-12-29
---

`(-x) as usize`, for an `x: u16` of 3, was 18446744073709551613 and not 65533, and `(-x) / 2`, `(-x) >> 4`, `-x < 5` and `-x == 65533` were as wrong, in every build and with every C compiler: C negates a number narrower
than `int` as an `int`, and nothing cut the answer back to what §5.1 says it is. Put in a variable first it was right, since that cuts it, which is why it was not seen: `let n = -x` and then `n as usize` is 65533. A signed one was right,
and so were `~`, `+` and the rest. The same line is in 0.4, 0.5 and 0.6.

Found by `tools/fuzz_constants.py`, made that day: a random expression as a `const`, a `static`, an array's length, an enum's value, a `case`, a default and at run time, all against the value §5.1 gives, worked out in Python.

## Where the code is

| What | Where |
|---|---|
| The cast | `crates/dz_c/src/lower/exprs.rs`, `ExprKind::Unary`, `UnaryOp::Neg` |
| The test | `negated` in `tests/run/hazards_arith`; `tools/fuzz_constants.py` |
