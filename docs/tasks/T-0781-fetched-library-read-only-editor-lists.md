---
id: T-0781
title: A fetched library is read-only, and the editor lists the project's libraries
milestone: M9
status: open
kind: feature
area: lsp
---

The user, 2026-12-22: a library should not change, and a file of one opened in the editor should
be locked, as Rust's are. And it is hard to look through a binding: its source is in the per-user
cache (`%LOCALAPPDATA%\dazzle\git`), nowhere in the project (in its `build/deps/` since T-0782).

- **Read-only: done** by T-0782. `std`'s sources already were when the editor opens them (`dz_lsp`,
  `lib.rs`). A git checkout was not, though `dz` trusts it never to be rewritten (T-0758), so an
  edit there was not noticed by a CMake build. A dependency by `path` stays editable.
- **To browse them**: T-0782 puts them in the project's `build/`, which may be enough. If not, a
  list of the project's dependencies in the editor's side bar, as rust-analyzer has. Go to
  definition and the symbol search already reach them.

## Where the code is

| What | Where |
|---|---|
| `std` marked read-only | `crates/dz_lsp/src/lib.rs`, `set_readonly` |
| checkouts made | `crates/dz_project/src/fetch.rs` |
| the symbol search | `crates/dz_lsp/src/ide.rs`, `workspace_symbols` |
| the extension | `editors/vscode/` |
