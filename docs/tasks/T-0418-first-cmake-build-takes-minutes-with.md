---
id: T-0418
title: No command only fetches and builds the dependencies, to start in the background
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

**Narrowed (2026-12-06).** The warning is done: a tree with no CMake cache yet says "the
first build of a library can take minutes; later ones reuse it" beside "building sdl2 with
CMake (Debug)" (`build_cmake_libraries`). CMake's own progress is not shown: its output is
kept for the error it may hold, and a line a step is enough to say it is not hung. **What is
left needs the user's call:** whether there is a command that only fetches sources and
builds the libraries, and its spelling (`dz fetch`, `dz build --deps`, or none, since `dz
check` already does it and an agent can start that in the background). It is a new command
or flag, so not chosen here.

## Where the code is

| What | Where |
|---|---|
| The message | `build_cmake_libraries`, `crates/dz/src/native.rs` |
