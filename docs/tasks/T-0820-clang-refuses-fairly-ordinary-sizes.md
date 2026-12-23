---
id: T-0820
title: clang refuses fairly ordinary sizes
milestone: M4
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-43](../audit-2026-12-22.md#aud-43): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/tests/deep.rs`
- `crates/dz_c/src/ir.rs`, about line 345

**Done** (2026-12-23): what a program may be long in no longer makes its C deep.

- A chain of more than 16 `else if`, and a text `switch`, which is one, is written step by step at one
  level, each branch ending in a `goto` to what follows the chain (`Stmt::If` in `print_stmt`,
  `crates/dz_c/src/ir.rs`). Where a condition makes a value that must be dropped, each step has its
  own label, and the drops follow them, last first, as they ran before. A shorter chain has the C it
  had.
- `a + b + c` has no brackets round `a + b`, for `+ * && || & | ^`, and a sum of integers is worked
  out in one unsigned type and cast back once, not at every step (`wrapping_operand`,
  `crates/dz_c/src/lower.rs`).
- clang is given `-fbracket-depth=1024`, for an expression nested on its right, which is as deep as it
  is written. Not more: clang reads brackets by recursion and overflows its own stack at a few
  thousand.

`crates/dz/tests/deep.rs` builds and runs a thousand terms, five hundred `||`, four hundred `else if`,
two hundred whose conditions make values to drop, and a text `switch` of four hundred cases. They pass
with TCC, clang, GCC and MSVC; MSVC stopped at 128 `else if` too, at its limit of nested blocks.
