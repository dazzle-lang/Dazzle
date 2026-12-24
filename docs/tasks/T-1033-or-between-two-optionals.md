---
id: T-1033
title: `a or b` between two optionals is an optional
milestone: M12
status: done
kind: feature
area: checker
filed: 2026-12-24
---

GAME-12 of the game audit: `a or b` where both are a `T?` gives a `T?`, so `a or b or 0` gives a `T`.
What was chosen beyond that is D-0215, open.

## Where the code is

| What | Where |
|---|---|
| when the `or` stays a `T?` | `crates/dz_check/src/check/or_clause.rs`, `or_stays_optional` |
| a chain with nothing left to replace, `DZ0211` | the same file, `never_absent` and `or_expr` |
| the chain, read from the left | `crates/dz_parse/src/expr.rs`, where `or` is parsed |
| the value put back in a `T?` | `crates/dz_c/src/lower.rs`, `or_expr` |

**Done** (2026-12-24). What the left side holds is moved into the result, and the right side runs only
where it holds nothing.

A clause is checked to learn what it gives, then again for the value, so one inside another was checked twice at each
level: 24 took over a minute. Each now settles it once (`or_settled`) and is checked in the way it settled.

Tests: `crates/dz_driver/tests/nested_or.rs`, 40 levels; `tests/run/or_chains` on tcc, clang, gcc and cl, `or_between_optionals` in
`tests/workspace/typed/`, `or_chains_that_are_not` in `typeerrors/`, `an_or_chain_reads_from_the_left` in
`crates/dz_parse/tests/parse.rs`.
