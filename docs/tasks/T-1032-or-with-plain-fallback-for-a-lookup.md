---
id: T-1032
title: `or` with a plain fallback gives a copy of what a lookup finds
milestone: M12
status: done
kind: feature
area: checker
filed: 2026-12-24
---

D-0189: `m.get(&1) or 0`, `xs.first() or 0`, `m.get(&k) or "none"`, `e.health or 7`.

## Where the code is

| What | Where |
|---|---|
| when the `or` gives a value, and which type | `crates/dz_check/src/check/or_clause.rs`, `or_copies` |
| the copy | the same file, `or_copied` |
| the error for what is not plain | the same file, `expect_or_clause` |

**Done** (2026-12-24). It is built as the `if let v = m.get(&k) { v } else { 0 }` it stands for, so
nothing after the checker knows of it: ownership, drops and the C are those of an `if let`. The
fallback runs only when nothing is found.

Not covered: a `!->` call that gives a reference, `find(k) or 0` with `fn find(…) !-> &i32`, is still
`DZ0523`. Its failure is an `Error`, and D-0189 is about a lookup.

Tests: `tests/run/or_copies` on tcc, clang, gcc and cl, `or_gives_a_copy` in `tests/workspace/typed/`,
`or_copies_only_plain_data` in `typeerrors/`, `tests/errors/handle_or_with_a_value_fallback.dz`.
