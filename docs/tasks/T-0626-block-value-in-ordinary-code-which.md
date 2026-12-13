---
id: T-0626
title: A { … } block is a value in ordinary code, which the spec does not say
milestone: none
status: open
kind: design
area: language
---

`let x = { let q = 4  q + 1 }` checks and runs, printing 5: the parser reads `{` in an
expression's place as a block (`ExprKind::Block`, `parse_primary` in
`crates/dz_parse/src/expr.rs`), and the checker gives it its last expression's value
(`block_valued`), as it does an `if`'s arm. Nothing in the spec says a block is an
expression: §10.1 says an `if` with an `else` is a value, and T-0621's decision assumed
ordinary code had no block expression. Found on 2026-12-13 while building T-0621, whose
`expr` macro expansions are now read as such a block.

Until T-0621 a block whose value was one of its own locals, `{ let q = 4  q }`, could not be
referred to: `println!("{}", { … })` was `DZ0413`, since the flow pass kept the dying local
as the value's place. T-0621 fixed that, so the form now works wherever it is written.

**To settle (the user's call):** keep it and say so in §10, as Rust's block expression,
which is what T-0621's expansions are; or refuse it outside an expansion, where `{` in an
expression's place would be an error pointing at `if` or a function. Language change either
way: a §21 row.

## Where the code is

| Where | |
|---|---|
| `crates/dz_parse/src/expr.rs`, `TokenKind::LBrace` in the primary expression | `{ … }` read as `ExprKind::Block` |
| `crates/dz_check/src/check.rs`, `ExprKind::Block` and `block_valued` | its value, its last expression |
| `crates/dz_parse/src/lib.rs`, `parse_expr` | an `expr` macro's `let`s and value, read as one (T-0621) |
| `docs/spec/10-statements-and-control-flow.md`, §10.1 | where a value-giving block would be said |
