---
id: T-0406
title: A CMake library is built by another compiler than the one that links the program
milestone: M7b
status: done
kind: bug
area: interop
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 8 of its report.

**What it is.** D-0090 promises that a CMake recipe is built by "the same compilers" `dz`
builds the program with, since a library built by one compiler and linked by another is the
classic mismatched-runtime bug. Since the C output that no longer holds when neither is named:

- the CMake build takes `build::find_compiler` (the old C++ build's lookup, clang++ first),
  then `c_compiler_for` its C driver: `clang` from `C:/LLVM`, MSVC ABI;
- the program's C is compiled and linked by `c_compiler` in `cbuild.rs`, whose fallback
  `system_c_compiler` tries `cc` first: MSYS gcc, the MinGW ABI.

The build said "using cc" and the link failed. The workaround was naming both in
`[build] cc = "clang"`, `cxx = "clang++"`.

**Why it matters.** Any machine with two toolchains on the path, which on Windows is common
(LLVM plus MSYS or Strawberry Perl's gcc), gets a CMake library it cannot link, and an
error that does not say why. On Linux, `cc` is usually gcc and `clang++` may be found first
for CMake, which mixes libstdc++ and libc++ for a library with C++ sources.

**Why it is this way.** `build_cmake_libraries` (`crates/dz/src/native.rs`) is called during
analysis, from `analyse_selecting_for_build` (`crates/dz/src/main.rs`), with the C++
compiler the CLI was given; that was the compiler before D-0145. The C build's choice
(`--cc`, `DZ_CC`, `[build] cc`, the bundled TCC, the system's) was added beside it.

**What it would take.** Compiler work only (`docs/log/`). One function choosing the C
compiler, as `cbuild::c_compiler` does but never TCC (a CMake recipe already rules TCC out,
`beyond_tcc`), and its C++ driver as `cxx_of` does; the CMake build takes both from it, and
`dz check` calls it the same way so a check and a build agree. The stamp already includes
the compilers, so a changed choice rebuilds. A unit test that, with `DZ_CC` cleared and set
by the test itself, the CMake compilers and the link compiler are one family.

**Done (2026-12-06).** `cbuild::cmake_compilers` chooses both: the C compiler as
`c_compiler` does (`--cc`, `DZ_CC`, `[build] cc`, else the system's), but never the bundled
TCC, and its C++ driver as `cxx_of` does. `build_cmake_libraries` takes them, so the
library is built by the compilers that link the program, and every command that analyses
(`check`, `fix`, `hir`, `placements`, `test`, `bench`, `c`) passes its `--cc` and `--cxx`
through, so a check builds the library a build would link. `native::c_compiler_for`, which
went the other way from a C++ compiler, is gone. The stamp holds both compilers, so a changed
choice rebuilds. The test is `a_cmake_library_is_built_by_the_compilers_that_link_the_program`
in `crates/dz/tests/run.rs`: with `DZ_CC` and `DZ_CXX` cleared, `--cc gcc` and then
`--cc clang` each leave CMake's cache naming that compiler and its C++ driver.

## Where the code is

| What | Where |
|---|---|
| CMake's compilers | `cmake_compilers`, `crates/dz/src/cbuild.rs`; used by `build_cmake_libraries`, `crates/dz/src/native.rs` |
| The program's | `c_compiler`, `named_c_compiler`, `system_c_compiler`, `cxx_of`, `crates/dz/src/cbuild.rs` |
| The call during analysis | `analyse_selecting_for_build`, which takes `cbuild::Compilers`, `crates/dz/src/main.rs` |
