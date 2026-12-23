---
id: T-0921
title: A C++ library's wrappers are kept in the project's build folder
milestone: M15
status: done
kind: feature
area: tooling
---

The user settled it in [T-0782](T-0782-fetched-libraries-sources-builds-are-kept.md) (2026-12-22): what is
compiled of a library is kept in the project's `build/`. The wrappers waited for
[T-0765](T-0765-c-library-wrappers-are-compiled-with.md), which made them cheap enough for each
project to compile its own.

**Done (r336).** They are in `build/wrap/<module>-<key>/`, one folder for each library, compiler and
set of flags, which the program, its tests and its profiled build share. `docs/log/tooling.md` says
why it is not under `build/c/`.

The per-user cache's `wrap/` and `git/` are left as they are, for a `dz` 0.5.

## Where the code is

| What | Where |
|---|---|
| the folder | `crates/dz/src/shared.rs`, `wrap_dir` |
| its key, and what is compiled there | `crates/dz/src/wrap.rs`, `build` |
| the tests | `crates/dz/tests/headers.rs`; `shared.rs`, `every_build_of_a_project_uses_one_folder_of_wrappers` |
