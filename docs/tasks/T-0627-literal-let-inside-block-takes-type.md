---
id: T-0627
title: A literal let inside a block takes the type the block's value is wanted as
milestone: none
status: done
kind: bug
area: check
---

`{ let w = 2; w }` added to a `usize` is `DZ0514`: the literal's `let` is `i32`, though the
block's value is wanted as a `usize`. T-0475 gives a literal-typed `let` the type of its
uses; a block's last expression is one of them, and so is what the block's value is used as.
Rust infers `w: usize` there. Found while building T-0626 (2026-12-13).

**Done when** `typed`'s `block_values` adds `{ let w = 2; w }` to a `usize` with no type
written, and a `let` in a block whose value is wanted as two types is still an error.

**Built (2026-12-13, r276).** A block whose value is wanted, ending in an expression that
reads literal-typed bindings, stands for them, as arithmetic of them does: a type wanted of
the block is wanted of each (`operand_reads`, keyed by the block's span). `typed`'s
`block_values` has `{ let w = 2; w }` and `{ let k = 3; k * 2 }` beside `usize`s;
`typeerrors`' `block_literal_wanted_twice` a binding typed `u8` by a use inside its block,
then the block added to a `usize`, DZ0514.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs` | `expr_inner`'s `ExprKind::Block` arm, which notes the block's reads in `operand_reads`; `want_literal_type`, `literal_reads_at` (T-0475) |
