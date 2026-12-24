---
id: T-1123
title: `let (a, mut b) = f()`
milestone: M22
status: done
kind: feature
area: language
filed: 2026-12-24
---

From [GAME-11](../audit-game-2026-12-24.md#game-11), answered by the owner on 2026-12-24.

Decided in D-0229: **The names of a tuple take `mut` one by one**, `let (a, mut b) = f()`, beside `let mut (a, b)`, which marks them all.

## Built

A name in a tuple pattern carries its own `mut` (`Pat::mutable`), which its binding is given beside the statement's. The formatter prints it, and the editor's hover says `let mut b` as for any other. VS Code's grammar colours `mut` wherever it is.

A `for`'s bindings take no `mut`, so `for a, mut b in xs` is refused as `for mut x in xs` is, with a help that says to bind the name again.

The help for assigning a name that is not `mut` names both spellings.

## Where the code is

| What | Where |
|---|---|
| the pattern, and `mut` read in it | `Pat` in `crates/dz_ast/src/lib.rs`, `parse_pat_element` and `refuse_second_mut` in `crates/dz_parse/src/stmt.rs` |
| the binding | `bind_pattern` in `crates/dz_check/src/check/patterns.rs` |
| printed back | `pat_str` in `crates/dz_ast/src/dump.rs`, which the formatter uses |
| the tests | `tests/run/mut_in_a_tuple`, `tests/errors/mut_in_a_tuple.dz`, `tests/errors/mut_where_it_marks_nothing.dz`, a line in `tests/parse/statements.dz` and `tests/fmt/statements.dz` |
