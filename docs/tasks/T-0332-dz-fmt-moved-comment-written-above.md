---
id: T-0332
title: dz fmt moved a comment written above a case arm
milestone: M20
status: done
kind: bug
area: tooling
---

**Done 2026-12-01.** Met adding aimed spells to the roguelike (T-0138): a comment on its own
line above `case Blink, Firestorm {}`, the last arm of `cast_spell`'s `switch`, was moved
by `dz fmt` to after the `switch`'s closing brace. It broke invariant 10: formatting changed
which code a comment stood above.

Any comment above a `case` or `default` moved. Above an arm with a body it went inside that
body, as its first line; above an empty arm, `{}`, it went to the next arm with a body, or
past the whole `switch`. A `switch` is printed into a string, and nothing placed the
comments between its arms, so the next block the printer entered took them as its own.
`formatting_keeps_every_comment_in_order` did not catch it: a moved comment kept its order
among the comments.

Each arm, and `default`, now takes the comments on their own lines before it, above its
`case`, as an array's elements already did (`own_line_comments_before`), and so does the
`}` for what follows the last arm. No other `.dz` file in the repository formats
differently.

## Where the code is

| Piece | Where |
|---|---|
| A `switch` printed: the arms, `default`, the comments before each | `ExprKind::Switch` in `expr_inner`, `crates/dz_fmt/src/lib.rs` |
| The test: comments above the first arm, an empty one, one with a body, `default`, and after the last | `a_comment_above_an_arm_stays_above_it`, `crates/dz_fmt/tests/fmt.rs` |
