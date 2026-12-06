---
id: T-0418
title: A first CMake build takes minutes with no warning, and there is no command that only builds dependencies
milestone: M7b
status: open
kind: feature
area: tooling
---

**Low priority.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 12 of its report.

**What it is.** `dz check` builds a CMake recipe before it can read its headers (D-0090:
a check reads the headers a build would). SDL2's first build takes minutes. `dz` prints
"building sdl2 with CMake (Debug)" and nothing more, so a command meant to be quick looks
hung.

**What it would take.** Compiler work only. On a first build of a tree, add that it can take
minutes and happens once; perhaps CMake's progress on a terminal. And a command that only
fetches sources and builds the libraries (`dz fetch`, or `dz build --deps`), so an agent can
start it in the background and go on. Whether that is worth a command is a small choice.

## Where the code is

| What | Where |
|---|---|
| The message | `build_cmake_libraries`, `crates/dz/src/native.rs` |
