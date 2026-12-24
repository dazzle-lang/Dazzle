---
id: T-1038
title: A `switch` with two `default`s drops the first one's body
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-24
---

`switch n { default { a() } case 1 {} default { b() } }` compiled, and ran `b` alone: the parser kept the last.
`dz fmt` deleted the first from the file. It was so before T-1035, and an `#if`'s `default` did the same.

## Where the code is

| What | Where |
|---|---|
| the ones after the first, kept in the tree | `crates/dz_ast/src/lib.rs`, `SwitchExpr::again`; `crates/dz_parse/src/expr.rs`, `parse_switch` |
| those an `#if` keeps | `crates/dz_driver/src/cfg.rs`, the `Switch` arm of `expr` |
| the refusal | `crates/dz_check/src/check/patterns.rs`, `switch` |

**Done** (2026-12-24). Each after the first is `DZ0548`, as a value two cases name is, pointing at both. The checker
says it, so what else is wrong in the `switch` is said beside it, and the formatter keeps them all. A
`case` written after the `default` is still taken, and the formatter still moves the `default` last.

Not covered: the body of a second `default` is not checked, only its names are looked up.

Tests: `tests/errors/switch_two_defaults.dz`; `tests/fmt/switch_defaults.dz`.
