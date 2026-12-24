---
id: T-1115
title: An `or` after an `if` of two `none`s, inside another arm, loses its value
milestone: M19
status: done
kind: bug
area: checker
filed: 2026-12-24
---

Found by the random programs, 2026-12-24 (seed 60116 of 300 from 60000).

```dazzle
fn f(n: i32) -> i32? {
    return if n == 1 { (if n == 2 { none } else { none }) or odd(7) } else { none }
}
```

An `if` or `switch` whose arms are all `none` waits for the arm around it to say whose `none` they are
(spec §9.1). It waited wherever it stood in that arm, as an operand or as a `let`'s value too, where the
arm's type says nothing about it. The `or` then had an optional of nothing on its left and was given no
type, so the C never stored its value: the function returned what was in memory, `32759` for `7`, with a
warning from clang. `let x = if n == 2 { none } else { none }` in an arm did not build at all
(`opt_never`), before chained `or` (r368 to r390) as well.

Only the value of an arm waits now. Every other expression is typed on its own, by the function's `T?`
or by DZ0521. The value of an `unsafe` block waits as a plain block's does. The language is unchanged.
The cases are in `tests/run/none_in_an_arm`.

## Where the code is

| What | Where |
|---|---|
| Whether an expression is an arm's value | `arm_value`, taken in `expr_inner`, `crates/dz_check/src/check/exprs.rs` |
| Set for a block's last expression and an `else` | `block_valued` in `check/stmts.rs`, `ExprKind::If` in `check/exprs.rs` |
| Giving the waiting `none`s their type | `settle_pending_nones`, `wait_with_arm` in `check/patterns.rs` |
