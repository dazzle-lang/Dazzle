---
id: T-1035
title: `#if` around the cases of a `switch`
milestone: M12
status: done
kind: feature
area: parser
filed: 2026-12-24
---

GAME-07 of the game audit, which the user took on 2026-12-24: `#if` … `#else` around the cases of a
`switch`, so that a command only the tools have is not in the player's program.

## Where the code is

| What | Where |
|---|---|
| parsed | `crates/dz_parse/src/expr.rs`, `parse_switch_case` |
| held | `crates/dz_ast/src/lib.rs`, `SwitchExpr::conditional` and `SwitchCase` |
| the branch kept, put among the cases | `crates/dz_driver/src/cfg.rs`, `cases` |
| formatted | `crates/dz_fmt/src/lib.rs`, `switch_cfg` |
| in a macro | `crates/dz_macro/src/walk.rs`, `cfg_cases` |

**Done** (2026-12-24). The cases kept take the place of the `#if`, before names are resolved, so nothing
after it knows of one: a variant with no case left is `DZ0513`, and what is left out may name what does
not exist.

Not covered: `#if` around the variants of an `enum` or a `union`, which is refused as it was. The audit's
way round there, a variant that is always there and a case that is not, now works with a `default`.

Tests: `tests/run/cfg_if_cases` on tcc, clang, gcc and cl, `tests/errors/cfg_if_cases_must_cover.dz`,
`tests/parse/cfg_if.dz` and `tests/fmt/cfg_if.dz`.
