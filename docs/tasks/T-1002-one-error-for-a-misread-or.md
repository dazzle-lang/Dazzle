---
id: T-1002
title: What is written after or return, and an & before the call, give one error that says so
milestone: none
status: done
kind: bug
area: checker
filed: 2026-12-24
---

GAME-03 and GAME-16 of `docs/audit-game-2026-12-24.md`. `f() or return as i32` reads as `f() or (return as i32)`,
and `&g() or return` as `(&g()) or return`. Both are as the grammar has it. The first gave three errors, one of
which advised the `as i32` that was already there; the second gave two, and the second advised an `error(…)`.

## Where the code is

| What | Where |
|---|---|
| an `or` clause | `crates/dz_check/src/check/or_clause.rs` |
| what follows the jump | there, `after_a_jump` |
| the source's text, for a help | `crates/dz_check/src/lib.rs`, `Ctx::text` |

**Done** (2026-12-24): one error each, whose help writes the line with its parentheses: `DZ0523` for a cast, an
operator or a `.` after a bare `return`, `break` or `continue`, and `DZ0525` for the `&`. Tests:
`tests/errors/{cast_after_or_jump,borrow_before_or}.dz`.

**Not covered**: `return 1 as i32` in a clause is a value to return and is still that; and `dz fix` does not
write the parentheses.
