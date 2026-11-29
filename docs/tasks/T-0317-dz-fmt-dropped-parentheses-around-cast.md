---
id: T-0317
title: "`dz fmt` dropped the parentheses around a cast before `<`, which then did not parse"
milestone: none
status: done
done: 2026-11-29
kind: bug
area: tooling
---

Found by [T-0138](T-0138-game-ten-thousand-lines-test-ties.md)'s roguelike, 2026-11-29:
`while (cells.len() as i32) < range` came out of `dz fmt` as `while cells.len() as i32 <
range`, which does not parse (DZ0201: `i32 <` opens generic arguments). Invariant 10 says
the formatter's output re-parses.

**Where the code is**

| Piece | Where |
|---|---|
| Parentheses put back by precedence, `expr_prec`, `binary_prec` | `dz_fmt/src/lib.rs`, the `Binary` arm of the expression printer |
| `ends_in_cast` | the same file |
| The test | `a_cast_before_less_than_keeps_its_parentheses` in `dz_fmt/tests/fmt.rs` |

**What it was.** The formatter prints each operand with only the parentheses precedence
needs, and a cast binds tighter than any binary operator, so it never kept them. Of the
operators that can follow a type, only `<` reads as something else; `>`, `<=`, `>=`, `<<`,
`>>` and `==` after a cast parse as written, and the parser had no part in this.

**Fixed.** A left operand of `<` that ends in a cast, a cast itself or an operator whose right
operand ends in one (`1 + n as i32`), keeps its parentheses. The rest lose theirs as before.
