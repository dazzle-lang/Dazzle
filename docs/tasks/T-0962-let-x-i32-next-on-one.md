---
id: T-0962
title: `let x: i32?; next()` on one line does not parse
milestone: M22
status: done
kind: bug
area: language
filed: 2026-12-23
---

From the audit of 2026-12-23, A16: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

Also after `>>` and `..`.

**Done** (2026-12-23): A `;` that is written ends its statement whatever is before it; only a line break is passed over
after an operator. The lexer dropped both alike.

`crates/dz_lex/tests/lex.rs`, `a_written_semicolon_ends_a_statement_where_a_line_break_would_not`.

## Where the code is

| What | Where |
|---|---|
| terminators | `crates/dz_lex/src/lexer.rs`, `apply_terminator_rules` |
