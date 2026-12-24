---
id: T-1104
title: Small things of a program built for the desktop and the web
milestone: none
status: done
kind: bug
area: diagnostics
filed: 2026-12-24
---

GAME-49 and GAME-55 of `docs/audit-game-2026-12-24.md`.

- `///` above a top-level `#if`, or one among a type's members, was "expected a declaration". It says now that
  the comment goes inside the branch, above what it is about, and the `#if` is read as ever. Among statements
  it was accepted, and is.
- A dependency named only in a branch this build leaves out was "never used" (DZ0313), so the desktop build
  asked for the web's to be removed. A key written before `::` in such a branch counts as a use. One
  opened with `open = true` and used there only by bare names is still reported.
- DZ0592, on a function C is to call, names the recipe's `same_thread` where the module imports C. Before, only
  DZ0594 did, which is met after adding the mark.
- With an empty Emscripten cache no system header is there to read, and DZ0702 sent the user to a newer
  libclang or to Visual Studio. It says to run `embuilder build sysroot`.
- A failed CMake step's help blamed the recipe's `options` whatever CMake had said. It names an option only
  where CMake's own message does.

Tests: `an_empty_emscripten_cache_is_told_how_to_be_filled` (needs Emscripten),
`a_failed_configure_blames_an_option_only_where_cmake_does`, `tests/errors/doc_comment_over_cfg_if.dz`, `a_dependency_of_another_builds_branch_is_used`,
`a_callback_without_its_mark_is_told_of_same_thread`.

## Where the code is

| What | Where |
|---|---|
| A doc comment above an `#if` | `at_cfg_if_after` in `crates/dz_parse/src/item.rs` |
| The branches left out | `Stripper::select` in `crates/dz_driver/src/cfg.rs` |
| The warning withdrawn | `withdraw_used_dependencies` in `crates/dz_driver/src/lib.rs` |
| DZ0592 | `settle_main_thread` in `crates/dz_check/src/check/main_thread.rs` |
| The help for Emscripten's missing headers | `unmade_sysroot` in `crates/dz_project/src/lib.rs` |
| The help for a failed CMake step | `build_cmake_libraries` in `crates/dz/src/native.rs` |
| The tests | `crates/dz/tests/run/web.rs`, `crates/dz/tests/run/libraries.rs`, `crates/dz_driver/tests/opened.rs`, `crates/dz/tests/run/interop.rs`, the error corpus |
