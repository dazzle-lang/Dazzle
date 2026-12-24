---
id: T-1083
title: The biggest files are split by topic
milestone: none
status: done
kind: feature
area: docs
filed: 2026-12-24
---

The user's ask, 2026-12-23: good project structure, but huge code files. Whole functions moved, by a
script that accounts for every line; none changed but its visibility.

| File | Lines before | Root now | Files beside it |
|---|---|---|---|
| `crates/dz_c/src/lower.rs` | 9,928 | 2,197 | 20 in `lower/`, by kind of statement and expression |
| `crates/dz_flow/src/ties/body.rs` | 9,469 | 2,504 | 13 in `ties/body/` |
| `crates/dz/tests/run.rs` | 8,176 | 1,304 | 11 in `run/` |
| `crates/dz_check/src/lib.rs` | 6,530 | 3,826 | `collect.rs`, `lower_type.rs`, `signatures.rs`, `instances.rs`, `constants.rs` |
| `crates/dz_c/src/runtime.rs` | 5,929 | 156 | the run-time's C as C, in `runtime/` |
| `crates/dz_project/src/lib.rs` | 5,093 | 2,792 | `load.rs`, `dependencies.rs`, `build_keys.rs`, `native_keys.rs` |
| `crates/dz_cppimport/src/clang.rs` | 5,092 | 2,938 | 6 in `clang/` |
| `crates/dz_flow/tests/placement.rs` | 4,801 | 799 | 5 in `placement/` |
| `crates/dz_flow/src/placement.rs` | 4,560 | 2,685 | 4 in `placement/` |
| `crates/dz_lsp/src/ide.rs` | 4,536 | 3,343 | 4 more in `ide/` |

A "Where the code is" table of an older task names the root: the function is in one of its files.
