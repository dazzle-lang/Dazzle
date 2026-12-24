---
id: T-0940
title: `dz test` runs the tests of a fetched library
milestone: M12
status: done
kind: bug
area: cli
filed: 2026-12-23
---

Found by checking the bindings, 2026-12-23. `dz test` in a project runs the `#[test]` functions of every
module it depends on, and spec §17.3 says "the project's". A library's tests then run from another
directory, over its user's build, and fail there: three of imgui 0.2.0's read `tests/fonts/…` and fail
in any project over it.

A `path` dependency is often the project's own: raylib's binding is `core/` and `gl/` under a root whose
tests are all theirs. So the likely rule is the root's modules and those reached by `path` inside its
folder, and not one fetched with `git`. The rule is the user's to settle, and goes in §17.3.

**Done** (2026-12-24, the user's call): that rule, for `dz bench` too, which runs the `#[bench]` functions of
the same modules. The others are not in the binary at all.

Test: `crates/dz/tests/harness.rs`, `a_librarys_tests_are_not_the_projects`.

## Where the code is

| What | Where |
|---|---|
| which modules are the project's | `crates/dz_project/src/lib.rs`, `Workspace::is_the_projects` |
| the harness's calls | `crates/dz_c/src/lib.rs`, `harnessed` in `lower` |
| how many there are | `crates/dz/src/main.rs`, `cmd_harness` |
