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
- **The C build takes it**, the only one there is since T-0342, so the "done when" below is
  reached by `dz run`.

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
of Ninja on the machine); on Linux every one did (2026-12-06, Debian 13), `cmake` through
the system's compiler with its note.

**Linux without the C library's development files (2026-12-06).** Tried under `bwrap`,
with an empty `/usr/include` and only the run-time libraries in the multiarch folder. The
build never reached TCC: `std` imports `stdlib.h` through libclang, and `DZ0702` said the
headers "come with the C++ compiler", which no longer needs installing and on Debian does
not bring them. Its help is now `dz_project::libc_dev_help`, per system: on Linux `sudo apt
install libc6-dev` (Debian, Ubuntu), `sudo dnf install glibc-devel` (Fedora), `sudo pacman -S
glibc` (Arch); on macOS `xcode-select --install`. With the headers there but not `crt1.o` or
`libc.so`, the link said "linking failed", or that the program's library `m` was missing;
`build::libc_missing` tells the C library's own files apart, and `cbuild::link_failed` says
they are not installed, with the same help. No fallback to a system compiler: the analysis
needs the headers before any compiler runs, and a GCC there has no `crt1.o` either. Tests:
`a_missing_c_library_is_told_apart`, `the_c_librarys_files_are_named_per_system` (unit, any
host), and `the_bundled_tcc_says_what_to_install_without_the_c_librarys_files` (Linux with the
bundled TCC, which `-Wl,-nostdlib` keeps from `libm.so`); CI's bundled-TCC step runs both
bundled-TCC tests.

**macOS: TinyCC cannot build Dazzle there (2026-12-06).** Read in TinyCC's sources at
`TCC_COMMIT`, which is still `mob`'s newest commit (2026-11-28), so no newer one changes it:

- TinyCC does target macOS: `configure` on Darwin builds `arm64-osx` or `x86_64-osx`
  (`TCC_TARGET_MACHO`, `tccmacho.c`), links against the SDK's `.tbd` stubs, found at run time
  through `libxcselect` (`tcc_add_macos_sdkpath`), and signs what it links with `codesign -s
  -`. Its `configure` bakes in the include folder `xcrun --show-sdk-path` gives on the machine
  that builds it, a versioned Xcode on GitHub's runners, so a release would have to name the
  command line tools' and `/Applications/Xcode.app`'s, as Linux's names each distribution's.
- **But its Mach-O output has no thread-local storage.** The code generator emits ELF's
  local-exec sequence on every non-Windows target: `%fs:`-relative with `R_X86_64_TPOFF32`
  (`x86_64-gen.c`, `gen_modrm_impl`), `mrs tpidr_el0` with `R_AARCH64_TLSLE_*` (`arm64-gen.c`,
  `arm64_sym`). Darwin has no TLS block there; its thread-locals go through TLV descriptors in
  `__thread_vars`, `__thread_data` and `__thread_bss`, none of which `tccmacho.c` writes. Its
  only TLS line is `case STT_TLS:` in `convert_symbol` (commit `256b4ef6`, 2026-05-13, "fix:
  TLS test failures on osx"), which lets such an object link, its variables laid out as
  ordinary data. TinyCC's own TLS tests are skipped there: `tests/tests2/Makefile`, `ifeq
  ($(CONFIG_OSX),yes)`, `SKIP += 144_tls.test 146_tls_extern.test # TLS runtime not supported
  on Mach-O`.
- **Every Dazzle program uses it**: the runtime's `_Thread_local` error text, error stamps
  and last error, and `dz_thread_statics_registered` (`crates/dz_c/src/runtime.rs`, which on
  macOS also calls dyld's `_tlv_atexit`), and every `#[thread_local]` static (`glue.rs`).
- **And on macOS a bundled TCC would not spare an install.** It reads the SDK's headers and
  links its `libSystem.tbd`, and `dz` loads libclang, all from Xcode's command line tools
  (the release carries no libclang there), which bring clang with them: a Mac that could
  build with TCC already has a compiler. TCC there would only make a debug build faster.

So the release carries no TCC on macOS (`cmd_tcc` says why), and Xcode's clang is the
system's compiler there.

**What is left.**

- **macOS: the user's call, since "Done when" names it.** Options:
  1. *Leave macOS on clang, and drop macOS from "Done when"* (recommended): installing nothing
     is out of reach on macOS anyway, since the SDK and libclang come with the tools that
     bring clang, and nothing else is gained but a faster debug build.
  2. *The runtime avoids `_Thread_local` under `__TINYC__` on macOS*: its own thread-locals
     and the `#[thread_local]` statics through `pthread_getspecific` keys, a call per access
     and a second path for thread statics' drops, then macOS added to `cmd_tcc` and CI.
  3. *Mach-O thread-locals in TinyCC*, upstream: TLV descriptors in the code generators and
     `tccmacho.c`; then macOS as 2's last step, with nothing in Dazzle's runtime.
- **Whether to bundle a C library on Linux, the user's call.** Without `libc6-dev` a build
  now says what to install (above). Options:
  1. *No: the message is enough* (recommended): it is one command, which most machines that
     have built anything have run, and the program links against the same glibc as every
     system library it uses (X11, OpenGL, ALSA, through raylib or SDL).
  2. *Bundle musl's headers, `crt1.o` and `libc.a` beside TCC*, and point both TCC and the
     `std` import's libclang at them: a static program, but one that cannot link a system
     library built against glibc, so a game would still need the system's; and a release
     larger by musl.
- **No compiler at all**, end to end: a Windows machine with no Visual Studio or LLVM running
  `dz new hello && dz run hello`. Since T-0342 (2026-12-05) C is the only output, so
  nothing stands in the way of trying it but the machine, which must be the user's own: CI's
  Windows runners have Visual Studio. Expected, not tried: as on Linux above, `std`'s import
  of `stdlib.h` comes first, and the release's libclang looks for MSVC's and the Windows SDK's
  headers (`crates/dz_cppimport/src/clang.rs`, `arguments`, passes no system folders on
  Windows), so with neither installed it is likely `DZ0702` before TCC runs. If so, the
  import would need the bundled TCC's own `include/` (its C library's and Windows API
  headers) when no Visual Studio is found, which is a choice of which headers `std` is
  checked against, and so worth asking.

**Done when** a machine with Dazzle installed and no C compiler runs `dz new hello && dz run
hello`, and `tests/run` passes through the bundled TCC on Linux, Windows and macOS.

## Where the code is

| What | Where |
|---|---|
| The C compiler chosen, and what TCC cannot build | `crates/dz/src/cbuild.rs` (`c_compiler`, `beyond_tcc`, `system_c_compiler`) |
| Finding the bundled TCC, and its `-B` | `crates/dz/src/toolchain.rs` (`bundled_tcc`, `command`) |
| The runtime's TCC-on-Windows parts | `crates/dz_c/src/runtime.rs` (`__TINYC__`: declarations, `dz_tell`, `dz_exact_fixed`) |
| Building TinyCC, packaging it, the smoke test | `tools/release.py` (`cmd_tcc`, `cmd_package`, `cmd_smoke`) |
| What to install for the C library's files, per system | `crates/dz_project/src/lib.rs` (`libc_dev_help`, used by the `std` import's `DZ0702`) |
| A link missing the C library's own files | `crates/dz/src/build.rs` (`libc_missing`), `crates/dz/src/cbuild.rs` (`link_failed`) |
| Where libclang finds the system headers `std` imports | `crates/dz_cppimport/src/clang.rs` (`arguments`, `macos_sysroot`) |
| The release and CI steps | `.github/workflows/release.yml` (Build TCC), `.github/workflows/ci.yml` (Bundled TCC, which runs every `the_bundled_tcc_*` test) |
| The tests | `crates/dz/tests/run.rs` (`the_bundled_tcc_builds_every_c_program`, `the_bundled_tcc_says_what_to_install_without_the_c_librarys_files`), `crates/dz/src/build.rs` (`a_missing_c_library_is_told_apart`, `the_c_librarys_files_are_named_per_system`) |
| Trying Linux without `libc6-dev` | `bwrap --bind / / --dev /dev --proc /proc --tmpfs /usr/include --tmpfs /usr/lib/x86_64-linux-gnu`, then `--ro-bind` back each run-time `.so` that `dz`, libclang and the program load (`ldd` lists them) |
| TinyCC's macOS evidence | its `tccmacho.c`, `x86_64-gen.c` (`gen_modrm_impl`), `arm64-gen.c` (`arm64_sym`), `tests/tests2/Makefile` (`CONFIG_OSX` skips) |
| D-0145's measurements of TCC | `docs/decisions/D-0145-c-is-the-foreign-interface-and.md` |
