---
id: T-1200
title: A constant is folded without its type, and has two values
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-24
---

Found by the audit of valid programs, 2026-12-24 (VS-01, VS-04, VS-12). What the compiler works out for
itself, an array's length, a `case` label, an enum's value, a divisor, was worked out in `i128` with no
type, by three folders that each knew some of the operators:

- `const N: u16 = 300u16 * 300u16` printed 24464, and `[N]u8` had 90000 elements.
- Two labels that differ after wrapping were one (`DZ0548`), and `x / D` was a division by zero
  (`DZ0580`) where `D` is not 0 in its type.
- A length took only `+ - * / %` and shifts, and an enum's value only a literal, though §5.3 and §7.4
  asked for a constant expression.
- A length past `isize::MAX` reached the C compiler.

**Done** (2026-12-24). One folder, `Ctx::fold`, gives a `Const`, a value and its type, wraps as the
program does and takes every operator, `as`, `if`, a block of one expression, another `const`, an enum's
variant with `as`, and a constant array's `.len`. Array lengths, `case` keys, zero divisors, enum values,
bit-field constants and `LOG_LEVEL` ask it. A length of untyped numbers is worked out as an `isize`, so
`[-7 / 2 + 10]u8` has 7 elements and `[2 - 3]u8` is told it is negative.

`#if` reads flags alone, there are no `const` generics, no attribute takes a number to work out, and a
macro folds nothing, so none of them needed it.

**Left out**, on purpose: `sizeof(T)` and `T::size`, which are the C compiler's to say (§5.3, §7.4), a block
with a `let` in it, and a call.

## Where the code is

| What | Where |
|---|---|
| the folder, its `Const` and how an operator wraps | `crates/dz_check/src/constants.rs` |
| an array's length | `crates/dz_check/src/lower_type.rs` |
| an enum's values | `crates/dz_check/src/collect.rs` |
| `case` labels | `crates/dz_check/src/check/patterns.rs` |
| a divisor that is zero | `crates/dz_check/src/check/operators.rs` |

Tests: `tests/run/constants_folded`; `tests/errors/{array_length_refused,enum_value_refused,constant_wraps_to_zero}`.
