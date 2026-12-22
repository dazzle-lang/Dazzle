---
id: T-0780
title: A library built from a pinned source is built once per user, not once per project
milestone: M15
status: dropped
kind: feature
area: tooling
---

**Dropped, the user's call (2026-12-22):** a library's build stays in the project's `build/`, so
deleting a project frees everything it built, and the PC does not fill with builds no one sees.
Its sources go there too, which are per user today (T-0782). What makes a first build fast is a
binding that ships its library built (T-0766), not a shared build of it.

What was measured and proposed, for the record:

A CMake library is built in `build/cmake/<lib>/<config>/` of each project, and a recipe's C and
C++ sources in `build/c/obj/`, though the source is one commit in the per-user cache. Two games
over the same SDL 2 binding on one machine have an SDL each, 3 minutes apiece (measured
2026-12-22: 182 s of a 344 s first build). And the install's path is an include folder of what
builds on SDL, so its wrappers' key differs per project: `imgui_sdl2`'s 715 were compiled again
for a copy of a project, most of another 150 s.

Wanted: a library whose source is a pinned checkout is built in the per-user cache, keyed by
commit, options, configuration and compiler, and every project uses that one. A vendored source
stays in the project. T-0766 (prebuilt libraries) then has a place to put what it downloads.

## Where the code is

| What | Where |
|---|---|
| the CMake tree's folder | `crates/dz_project/src/cmake.rs`, `CmakeBuild::dir` |
| the CMake build | `crates/dz/src/native.rs`, `build_cmake_libraries` |
| a recipe's sources | `crates/dz/src/native.rs`, `build_libraries` |
| the per-user cache | `crates/dz/src/shared.rs`; `dz_project::fetch::is_pinned_checkout` |
