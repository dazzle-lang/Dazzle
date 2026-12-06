---
id: T-0408
title: A pkg-config file's -l that names no installed library is linked anyway
milestone: M7b
status: open
kind: feature
area: interop
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 10 of its report. Not reproduced here; it matches SDL2's
known behaviour.

**What it is.** A CMake recipe links what its installed pkg-config file says (D-0090).
SDL2's Debug build installs `SDL2-staticd.lib`, with the `d` its `SDL_CMAKE_DEBUG_POSTFIX`
adds, while its `sdl2.pc` says `-lSDL2-static`. `dz` builds CMake's `Debug` for a debug
build, so the link failed. The agent's workaround was the option
`SDL_CMAKE_DEBUG_POSTFIX = ""`.

**Why it matters.** The library is SDL2's bug, but `dz` chose the configuration, and a user
cannot see from the link error that a file of nearly that name was installed. Other
libraries add a Debug postfix too, often through `CMAKE_DEBUG_POSTFIX`.

**What it would take.** Compiler work only. After reading an install, check each `-l` its
pkg-config file names against the libraries the install holds. One that is missing, where a
file with the name plus a postfix (`d`, `_d`, `-d`) exists, is reported with both names and
the fix (the library's postfix option); or linked by the file that exists, with a note.
Which of the two is a small choice to make when building it; the report is the least. Also
consider passing `-DCMAKE_DEBUG_POSTFIX=` by default, which is harmless for libraries that do
not use it but does not reach SDL2's own variable. Unit test in `dz_project::cmake` over an
install folder written by the test.

## Where the code is

| What | Where |
|---|---|
| Reading the install | `read_install`, `read_pc`, `crates/dz_project/src/cmake.rs` |
| The configure line | `build_cmake_libraries`, `crates/dz/src/native.rs` |
