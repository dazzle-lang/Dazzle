---
id: T-0627
title: A literal let inside a block takes the type the block's value is wanted as
milestone: none
status: open
kind: bug
area: check
---

`{ let w = 2; w }` added to a `usize` is `DZ0514`: the literal's `let` is `i32`, though the
block's value is wanted as a `usize`. T-0475 gives a literal-typed `let` the type of its
uses; a block's last expression is one of them, and so is what the block's value is used as.
Rust infers `w: usize` there. Found while building T-0626 (2026-12-13).

**Done when** `typed`'s `block_values` adds `{ let w = 2; w }` to a `usize` with no type
written, and a `let` in a block whose value is wanted as two types is still an error.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs` | T-0475's literal `let` typed by its uses; `ExprKind::Block`, `block_valued` |
