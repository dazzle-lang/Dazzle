---
id: T-0777
title: The other files too large to read: lower.rs, ties/body.rs, dz_check's lib.rs, clang.rs, run.rs
milestone: none
status: open
kind: feature
area: tooling
---

From the review of 2026-12-22 (T-0776). Five files hold a third of the compiler, and
`check.rs` was the first split. The others, each by topic, code moved and not changed, one
commit a file:

| File | Lines | What it is |
|---|---|---|
| `crates/dz_c/src/lower.rs` | 8,866 | one `impl` of 7,519 lines |
| `crates/dz_flow/src/ties/body.rs` | 8,100 | one `impl` of 5,812 |
| `crates/dz_check/src/lib.rs` | 6,148 | types, entry points and helpers |
| `crates/dz_cppimport/src/clang.rs` | 4,791 | one walker |
| `crates/dz_project/src/lib.rs` | 4,424 | the manifest, the loader, C recipes |
| `crates/dz/tests/run.rs` | 7,481 | 150 tests |

Then the functions no one can hold in their head: `expr_inner` (1,023 lines), `ties::body`'s
`expr` (873), `report` (834), `call` (739), `invoke` (684), `cbuild::build` (603). And a check
in CI that no file passes 2,000 lines, or the size it has now where it is larger, so none grows
back.

How `check.rs` was held to the same behaviour: the C of every program in `tests/run` and
`tests/workspace` and the diagnostics of every file in `tests/errors`, from the compiler before
and after, compared byte for byte. It takes three minutes.
