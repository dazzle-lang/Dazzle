---
id: T-0662
title: A recipe built by CMake, built for the web through emcmake
milestone: M18
status: open
kind: feature
area: build
---

**Left from T-0501 (2026-12-15).** A web build compiles a recipe's `sources` with `emcc`, but a
recipe with `cmake` is still configured with the host's compilers (`cmake_compilers`), so its
library is built for the host and the web link fails. `tests/run/cmake` fails to build for the
web. Neither breakout nor the roguelike has one; SDL and Box2D's examples do.

**What it would take.** For the web, CMake configured through Emscripten's toolchain file
(`$EMSDK/upstream/emscripten/cmake/Modules/Platform/Emscripten.cmake`, which `emcmake` passes),
in an install folder of its own beside the host's, and its usage file read as for any build.
A test: `tests/run/cmake` built for the web.

**Where the code is**

| What | Where |
|---|---|
| CMake configured, built, installed | `crates/dz/src/native.rs` (`build_cmake_libraries`) |
| The compilers it is given | `crates/dz/src/cbuild.rs` (`cmake_compilers`) |
