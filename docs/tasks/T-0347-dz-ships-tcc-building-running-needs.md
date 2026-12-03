---
id: T-0347
title: dz ships TCC: building and running needs no compiler installed
milestone: none
status: open
kind: feature
area: tooling
---

**What it is.** Installing Dazzle is all it takes to build and run a program (the user's
call, 2026-12-03): no C compiler to install, nothing to put on the `PATH`, unlike C and C++.
`dz` carries TCC, and a debug build uses it when no compiler is named (D-0145's direction:
a fast compiler for a debug build, release builds through clang, GCC or MSVC).

**Why it matters.** Today a first `dz run` on a fresh Windows machine fails for want of a
compiler, and the install guide has to send the user to Visual Studio or LLVM first. With
TCC inside, `dz new` then `dz run` works on any machine, and a one-function edit of a
4,000-line game rebuilds in about a quarter of a second (D-0145's measurements).

**What it takes.**

- **How it is carried.** TCC is LGPL-2.1, Dazzle MIT. Shipped as a shared library beside
  `dz` (`libtcc.dll`, `libtcc.so`, `libtcc.dylib`), loaded at run time as `dz_cppimport`
  loads libclang, LGPL asks only that it be replaceable and its source offered. Linked
  statically into `dz`, every release would carry LGPL's relinking terms. Driving libtcc in
  process also saves a process per file; the `tcc` executable beside `dz` is the simpler
  first step.
- **What comes with it**: TCC's own headers and `libtcc1.a`, and on Windows its `win32`
  headers and the `.def` files it links the system's DLLs through, since it cannot read
  MSVC's libraries. The release workflow (`.github/workflows/release.yml`) builds TCC from a
  pinned commit for each platform and puts it in the archive and the installers.
- **Which compiler is chosen.** `--cc`, then `DZ_CC`, then for a debug build the bundled
  TCC, then the search `cbuild.rs` does today (`c_compiler`). An optimised build never takes
  TCC unless asked: it has no optimiser to speak of.
- **What TCC cannot build.** A recipe's library written for GCC or MSVC alone, a CMake
  build, the Objective-C macOS needs for a window: such a project's debug build falls back to
  the system's compiler, and says why. On macOS TCC's Mach-O support is the question to
  answer first.
- **CI**: a row that builds and runs `tests/run` with only the bundled TCC, no compiler on
  the `PATH`.

**Done when** a machine with Dazzle installed and no C compiler runs `dz new hello && dz run
hello`, and `tests/run` passes through the bundled TCC on Linux, Windows and macOS.

## Where the code is

| What | Where |
|---|---|
| The C compiler chosen, the C build | `crates/dz/src/cbuild.rs` (`c_compiler`, `cmd`) |
| Loading a shared library at run time, as libclang is | `crates/dz_cppimport/src/clang.rs` |
| The release archives and installers | `.github/workflows/release.yml` |
| D-0145's measurements of TCC | `docs/decisions/D-0145-c-is-the-foreign-interface-and.md` |
