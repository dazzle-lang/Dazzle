---
id: T-1099
title: The help for `drop(x)` said `Drop`
milestone: none
status: done
kind: bug
area: diagnostics
filed: 2026-12-24
---

GAME-35 of `docs/audit-game-2026-12-24.md`, the message. `drop(xs)` is DZ0301, and its help was "did you mean
`Drop`?", the trait. It says now how a value ends before its scope does: in a block of its own, or passed by
value to a function.

A name in `std` for that function is a design question, left in the audit for the user.

Test: `dropping_a_value_by_name_is_told_how_one_ends`.

## Where the code is

| What | Where |
|---|---|
| Names other languages have, and what to write | `habit` in `crates/dz_resolve/src/walk.rs` |
| The test | `crates/dz/tests/fix.rs` |
