---
id: T-0940
title: `dz test` runs the tests of a fetched library
milestone: M12
status: open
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
