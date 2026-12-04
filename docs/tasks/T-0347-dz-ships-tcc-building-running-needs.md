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

**Decided (2026-12-04, the user's calls).**

- **TCC is a program of its own beside `dz`**, `lib/tcc/tcc` in the release, run once per
  file as any C compiler is. Not linked into `dz`: libtcc compiles under one global lock, so
  a build in one process compiles its files one at a time, and a crash in TCC would take `dz`
  down with it. Nor compiled into `dz` and run as `dz` itself (as `zig cc` is): a release
  already carries a `lib/` for libclang, and CI can build TCC as the release does. LGPL-2.1
  is met by shipping TinyCC's licence and its source's address; replacing it is replacing
  the files.
- **Only the C backend takes it** (`--backend c`), until C is the default (T-0342): no
  fallback from a `dz run` that finds no C++ compiler, which T-0342 would then delete. So
  the "done when" below is reached by T-0342; until then it is `dz run --backend c`.

**Done so far (2026-12-04).**

- **Which compiler is chosen** (`cbuild::c_compiler`): `--cc`, then `DZ_CC`, then for a debug
  build the TCC beside `dz` (`toolchain::bundled_tcc`: `lib/tcc/` beside the executable or
  its folder), then the system's. `toolchain::command` gives the bundled one `-B` with its own
  folder, so it finds its headers and `libtcc1.a` wherever the release was unpacked. A
  library built with CMake, one with C++ sources or compiled as Objective-C, or macOS
  frameworks to link: the build says so in a note and uses the system's compiler.
- **The release** (`tools/release.py tcc`): TinyCC's `mob` branch at a pinned commit
  (`TCC_COMMIT`), from GitHub's mirror of repo.or.cz. On Linux, `configure` is given the C
  library's folders of Debian, Fedora and Arch, not only those of the Ubuntu that builds it.
  On Windows, MSVC builds it (`vcvars64.bat`, found as `dz` finds `cl.exe`), and `tcc
  -impdef` writes `kernel32.def` and `shell32.def` from the build machine's DLLs: TCC's own
  are Windows Server 2003's. The archive holds `lib/tcc/` and `LICENSE-TCC.txt`; the smoke
  test builds its program through C too and checks the stamp names the bundled TCC.
- **The runtime under TCC on Windows** (`dz_c/src/runtime.rs`, `__TINYC__`): it declares the
  SRW locks, condition variables, `INIT_ONCE` and the precise clock that TCC's headers lack;
  tells a position by `fgetpos`, since `msvcrt.dll` has no `_ftelli64`; guesses with
  `floor(x + 0.5)` where it used `nearbyint`; and prints `{:.N}` itself, exactly and rounded
  half to even (`dz_exact_fixed`), since `msvcrt.dll`'s `printf` rounds a half away from
  zero and prints 17 digits then zeros. `float_text` now pins those cases on every compiler.
  The link names `shell32` for TCC.
- **CI**: the Linux and Windows rows build TCC as the release does, put it in
  `target/lib/tcc/`, and run `the_bundled_tcc_builds_every_c_program`
  (`crates/dz/tests/run.rs`): every program of the C backend's list, a debug build with no
  compiler named, each built by the bundled TCC (its stamp says so) and printing its
  `expected.txt`, but `cmake`, which says why it is not.

On Windows, every program of the list passed through the bundled TCC (but `cmake`, for want
of Ninja on the machine); Linux has run only in CI.

**What is left.**

- **macOS**: whether TCC's Mach-O output builds Dazzle. Until then the release carries no TCC
  there (`cmd_tcc` says so), and Xcode's clang, which any Mac that builds anything has, is
  the system's compiler.
- **Linux without the C library's development files**: TCC uses the system's headers,
  `crt1.o` and `libc.so`, from `libc6-dev` or `glibc-devel`. A machine without them needs
  them installed, or a bundled C library (musl) later.
- **No compiler at all**, end to end: a Windows machine with no Visual Studio or LLVM running
  `dz new hello && dz run hello`, once C is the default (T-0342).

**Done when** a machine with Dazzle installed and no C compiler runs `dz new hello && dz run
hello`, and `tests/run` passes through the bundled TCC on Linux, Windows and macOS.

## Where the code is

| What | Where |
|---|---|
| The C compiler chosen, and what TCC cannot build | `crates/dz/src/cbuild.rs` (`c_compiler`, `beyond_tcc`, `system_c_compiler`) |
| Finding the bundled TCC, and its `-B` | `crates/dz/src/toolchain.rs` (`bundled_tcc`, `command`) |
| The runtime's TCC-on-Windows parts | `crates/dz_c/src/runtime.rs` (`__TINYC__`: declarations, `dz_tell`, `dz_exact_fixed`) |
| Building TinyCC, packaging it, the smoke test | `tools/release.py` (`cmd_tcc`, `cmd_package`, `cmd_smoke`) |
| The release and CI steps | `.github/workflows/release.yml` (Build TCC), `.github/workflows/ci.yml` (Bundled TCC) |
| The test | `crates/dz/tests/run.rs` (`the_bundled_tcc_builds_every_c_program`) |
| D-0145's measurements of TCC | `docs/decisions/D-0145-c-is-the-foreign-interface-and.md` |
