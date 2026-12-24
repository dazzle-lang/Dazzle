---
id: T-1101
title: A struct literal in a condition was not told of its parentheses
milestone: none
status: done
kind: bug
area: parser
filed: 2026-12-24
---

GAME-41 of `docs/audit-game-2026-12-24.md`. `if V{ x: 2 }.big() {` was "expected end of statement, found `:`"
and one more error at the block. It is one error now, that a struct literal there needs parentheses, with a
certain fix; the literal is read as one, so the rest of the function parses.

Seen where the `{` is followed by `name:` and no loop. `V{}` and `V{ 1, 2 }` could begin the block, and get what
they got before.

Tests: `a_struct_literal_in_a_head_is_one_error`, `a_struct_literal_in_a_condition_is_given_parentheses`.

## Where the code is

| What | Where |
|---|---|
| Seen and read | `at_literal_in_a_head`, `parse_literal_in_a_head` in `crates/dz_parse/src/expr.rs` |
| A fix for a report made earlier | `fix_after` in `crates/dz_parse/src/lib.rs` |
| The tests | `crates/dz_parse/tests/parse.rs`, `crates/dz/tests/fix.rs` |
