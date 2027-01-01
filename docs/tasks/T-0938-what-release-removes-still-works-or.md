---
id: T-0938
title: What a release removes still works, or is rewritten, in a module for an older one
milestone: M12
status: done
kind: feature
area: project
filed: 2026-12-23
---

When a release removes a keyword or a spelling, a library made for the one before stops building, though
nothing is wrong with what it does (D-0196, point 2).

**What 0.7 stops, from §21's rows since r511, and from every program of 0.6's own tests read with its modules marked
`dazzle = "0.6"`:**

| What | In a module for 0.6 |
|---|---|
| a name `std` gained that a library it opens has too | the library's |
| a method `std` gained that a library's or its own trait gives the type too | the trait's |
| `fn main` (r538), `Process::flush()` (r543), `p as i32` of a pointer (r529) | `dz fix` rewrites it |
| `(^cstr)?` (r528), `void` for a type argument (r536) | still taken |
| static text in a tuple, an arm or a `T` keeps its type (r525) | a `&str`, as it was |
| r514, r519, r524, r526, r531, r532 | refused: unsafe, or it did not build |

No keyword went, so the lexer and the parser are not told the line. The names 0.6's `std` had are in `std_names/0.6.txt`; a test
fails when the version moves on and the release before it has no list.

## Where the code is

| What | Where |
|---|---|
| The line, and what `std` had in that release | `crates/dz_project/src/compat.rs`, `older_std`, `is_before` |
| The list, and what makes it | `crates/dz_project/src/std_names/`, `tools/std_names.py` |
| A bare name | `find_opened`, `crates/dz_resolve/src/lib.rs` |
| A method | `crates/dz_check/src/check/older.rs`, called from `calls.rs` and `trait_calls.rs` |
| What is still taken | the uses of `is_before_0_7` in `crates/dz_check/src` |
| The tests | `tests/run/older_library`, `a_module_for_an_older_dazzle_is_rewritten` in `crates/dz/tests/command.rs` |
