---
id: T-1511
title: `--cxx` does not build a library's own C++ sources
milestone: M12
status: done
kind: bug
area: dz
filed: 2026-12-28
---

**What was wrong.** Spec §16.5 says the C++ compiler, named by `--cxx`, `DZ_CXX` or `[build] cxx`, builds a vendored library's C++ sources. It built only the wrappers and the link: the sources went to the C
compiler's driver, `clang -x c++`, whatever was named. With `--cc cl` the named one was never run where the program imports no C++ header, and where it does the wrappers were given `cl.exe`'s flags, `/Od` and `/Z7`, so
`--cc cl --cxx clang++` ended in "this is a bug in dz". Found by writing the test of `--cxx` that T-0882 asked for.

**What it does now.** Each source is compiled by the compiler of its language, with the build's optimisation in that compiler's spelling, and so are the wrappers. `cl.exe` and `clang++`, which share an ABI on Windows, build
`tests/run/cppinterop` together. MinGW's and Visual Studio's still do not link with each other, which no flag can cure.

**Held by** `the_cxx_flag_names_the_cpp_compiler` in `crates/dz/tests/library.rs`, which failed with `DZ_CC=cl`.

## Where the code is

| What | Where |
|---|---|
| Each source's compiler | `build_libraries` in `crates/dz/src/native.rs` |
| Which compiler, and its flags | `cxx_of` and `with`, `build`, in `crates/dz/src/cbuild.rs` |
