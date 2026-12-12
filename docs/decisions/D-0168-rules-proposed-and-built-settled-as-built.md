---
id: D-0168
title: Rules the spec proposed and the compiler built are settled as built
status: decided
---

**Decided by the user, 2026-12-12 (T-0599).** Each of these was marked proposed in the spec
until the markers were taken out (2026-12-12), and each was built and in use. They are the
rule as the spec states it:

- **Receivers are auto-referenced, free calls are not** (§5.2): `buf.resize(8)` passes `&mut
  buf`, and `resize(buf, 8)` is refused, so a call site says what may change. As in Rust.
- **Tuples, nested destructuring, `if let` patterns and packs** (§5.4, §9.4, §8.7). As in
  Rust.
- **No implicit `it`** (§9.4): `it` is an unknown name. Rust has none either; Kotlin's is
  the habit this keeps out.
- **`f(a<b, c>(d))` is a generic call** (§3.3), where Rust reads two comparisons and writes
  its generic call `a::<b, c>(d)`.
- **Generic parameters are inputs, associated types outputs** (§8.5), which all of `std`
  uses. As in Rust.
- **`#expr_text`** (§12.7): an expression's text as a `&str`, as Rust's `stringify!`.
- **`dz fmt` removes semicolons** (§2.2).
- **`Mutex<T>`** (§22.10) and **`spawn`** (§22.11), as D-0114 and D-0117 describe them, which
  this settles; what those two leave open stays later work.

Decided with them, and built after (T-0599):

- **A bitwise operator as a comparison's operand is parenthesised** (§11.1, `DZ0222`):
  Dazzle reads `a & b == c` as `(a & b) == c`, C as `a & (b == c)`, so written bare it
  misleads one reader or the other.
