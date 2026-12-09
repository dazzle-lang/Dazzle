---
id: T-0518
title: A `<` after a cast's type compares unless it opens generic arguments that close: `k as i64 < max`
milestone: M20
status: done
done: 2026-12-09
kind: feature
area: language
---

Met by an agent writing a benchmark in Dazzle, 2026-12-09: `if k as i64 < MAX {` did not
parse (DZ0201, "expected `>` to close the generic arguments", at the `{`), because a type
read its `<` as generic arguments always, and `as` is followed by a type. It was the one
change that program needed to compile, and the second time the trap was met: T-0138's
roguelike met it through `dz fmt` (T-0317), which was fixed in the formatter and left the
rule as it was. Rust has the same rule; agents do not carry the habit over.

**Decided 2026-12-09 (the user), of three ways:** a `<` after a cast's type is generic
arguments only if they close; otherwise it compares (spec §11.1). Not taken: the built-in
number names never taking generic arguments, which leaves `x as Meters < limit` failing, and
a better error alone.

**Where the code is**

| Piece | Where |
|---|---|
| The flag set while the type after `as` is parsed | `parse_casts` in `dz_parse/src/expr.rs`; `Parser::cast_type` in `dz_parse/src/lib.rs` |
| The first path of that type takes it, `GenericsMode::Cast` | `parse_path_inner` in `dz_parse/src/ty.rs` |
| Generic arguments tried and rolled back | `try_parse_cast_generic_args` and `speculative_args` (shared with `try_parse_generic_args`) in `dz_parse/src/ty.rs` |
| An array size in the type is its own expression | the `LBracket` arm of `parse_type`, same file |
| Tests | `a_less_than_after_a_cast_compares`, `generic_arguments_after_a_cast_are_still_taken` in `dz_parse/tests/parse.rs`; `a_cast_before_less_than_keeps_its_parentheses` in `dz_fmt/tests/fmt.rs` |

**The rule.** After `as`, a `<` opens generic arguments when what follows reads as types
closed by `>`, so `x as Vec<Vec<i32>> < y` is still a generic cast compared after. Where
they close, two cases still compare, since nothing postfix follows a cast: an operand
straight after the `>` (`f(x as T < a, b > c)`, two arguments), and a `>>` written as a
shift (`x as T < a >> 2`). Every other comparison reading would be chained, an error. Every
program that parsed before parses the same, but for `x as T < a >> 2`, which had been
`(x as T<a>) > 2` and is now `(x as T) < (a >> 2)`.

**The formatter** still writes the parentheses, and adds them to `k as i64 < max`: bare,
whether the output re-reads as the same tree would depend on what follows the `<`.
