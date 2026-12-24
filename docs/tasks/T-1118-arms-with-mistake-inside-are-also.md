---
id: T-1118
title: Arms with a mistake inside are also told they disagree
milestone: M22
status: done
kind: bug
area: check
filed: 2026-12-24
---

Found while reading what the random programs were refused for, 2026-12-24. With
`if k { (1, missing) } else { (2, 3) }` the missing name was an error, and so were the arms: "this `if`'s
arms disagree: `(i32, {unknown})` and `(i32, i32)`". One mistake is one error (invariant 6).

**Done** (2026-12-24). `join_arms` (`crates/dz_check/src/check/stmts.rs`) says nothing of a type that has
the error type anywhere in it (`Ty::mentions_error`). Test: `tests/errors/arms_with_a_mistake_inside.dz`.
