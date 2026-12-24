---
id: T-0988
title: Comparing two optional reference parameters fails in the C backend
milestone: M22
status: done
kind: bug
area: types
filed: 2026-12-23
---

An optional is compared only with `none` or with a value of what it holds (spec §9.4), and `a == b` of two
`String?` is `DZ0514`. Of two `&String?` it was accepted, and then "not built yet" by the C backend
(`DZ0801`). Found by the agent that fixed T-0942 to T-0963.

**Done** (2026-12-23): the check looks through the reference, and `&String? == none` is accepted as before.
Test: `tests/errors/compare_lent_optionals.dz`.

## Where the code is

| What | Where |
|---|---|
| what `==` takes of an optional | `crates/dz_check/src/check/operators.rs`, `optional` |
