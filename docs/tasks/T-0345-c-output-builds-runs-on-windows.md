---
id: T-0345
title: The C output builds and runs on Windows, through MSVC and clang
milestone: none
status: done
kind: feature
area: codegen
---

**What it is.** The C output ([T-0341](T-0341-c-backend-builds-every-program-c.md)) builds
every program of `tests/run`, every example but `sdl3` and every benchmark on Linux and macOS,
through clang, GCC and TCC. On Windows it has never been tried: the C run test returns early
there (`c_backend_programs_produce_their_expected_output` in `crates/dz/tests/run.rs`, "not
tried on Windows yet"). This task makes `dz build --backend c` work on Windows through MSVC's
`cl.exe` and through clang, and runs the test there in CI.

**Why it matters.** D-0145 makes C Dazzle's only output
([T-0342](T-0342-c-only-output-c-backend-c.md)), and Windows is a supported platform, MSVC's
`cl.exe` among its compilers since M21: the C++ backend cannot be removed while Windows builds only through it.

**What it takes.**

- **The runtime's natives** (`crates/dz_c/src/runtime.rs`) are POSIX's and Linux's: files by
  `FILE*` and `<dirent.h>`, the clocks by `clock_gettime`, threads by `pthread`, a `Mutex`
  by a Linux futex, `#[thread_local]` statics' drops by a `pthread_key_t`, the pool's lock
  and condition variables by `pthread`. Each needs its Windows half, as the C++ runtime has
  one (`crates/dz_cpp/src/runtime.rs`, every `#if defined(_WIN32)`): `CreateThread`,
  `WaitOnAddress` or an SRW lock and condition variable, `QueryPerformanceCounter`,
  `FindFirstFileW`, an FLS callback for a thread's statics.
- **The build** (`crates/dz/src/cbuild.rs`) passes GCC's and clang's flags (`-std=c11`,
  `-Wall -Wextra`, `-O2`, `-flto=thin`, `-fno-strict-aliasing`): `cl.exe` takes `/std:c11`,
  `/W4`, `/O2`, `/GL` with `/LTCG`, and has no `-fno-strict-aliasing` (it assumes none).
  `crates/dz/src/toolchain.rs` already finds Visual Studio's tools for the C++ build
  (`is_msvc`, `msvc_tool`).
- **The C itself**: what MSVC's C11 lacks or spells otherwise. `<stdatomic.h>` needs
  `/experimental:c11atomics` (or Interlocked functions), `_Thread_local` is
  `__declspec(thread)` before VS 17.8, `__attribute__((cold, noreturn))` and
  the runtime's `__builtin_popcountll`, `__builtin_ctzll`, `__builtin_clzll` and
  `__builtin_unreachable` need `_MSC_VER` spellings (`__popcnt64`, `_BitScanForward64`,
  `__assume(0)`), and a zero-length array or an empty struct is an error. `dz_mulhi64`
  already has a path for a compiler with no 128-bit integer. The generated C must compile at `/W4` with no warning, as the
  C++ output does (invariant 7).
- **CI**: the `windows` and `msvc` rows of `.github/workflows/ci.yml` run the C run test, and
  `cfg!(windows)`'s early return in `run.rs` goes. TCC is not in CI on any platform yet; the
  Linux row could install it and run the same test with `DZ_CC=tcc`.

**Done when** `cargo test -p dz --test run c_backend` passes on the `windows` (clang) and
`msvc` rows of CI with no warning from the C compiler, and the examples that build on
Windows through C++ build through C.

## What was done (2026-12-03)

Every program of `tests/run` runs through the C output on Windows, debug and optimised,
warning-clean, through clang, `cl.exe` (VS 17.8) and MinGW's gcc; every example but `sdl3`
builds through clang and `cl.exe` with no warning. `docs/log/tooling.md` has the detail.

- **The runtime** has a Windows half for each POSIX native, ported from the C++ runtime's:
  paths, arguments and the environment in UTF-16, a console written with `WriteConsoleW`,
  `_beginthreadex`, SRW locks for `Mutex`, the memory tracker and the pool (with condition
  variables), the performance counter, and a fiber-local slot's callback for a thread's
  statics. `<stdatomic.h>` stays: `cl.exe` has it behind `/experimental:c11atomics`, so no
  Interlocked spelling was needed. The type table's `pthread_once` is the runtime's own
  `dz_run_once`.
- **The build** speaks `cl.exe` through `toolchain.rs`; finds a C compiler as the C++ build
  finds its compiler (`cc`, `clang`, `gcc`, then Visual Studio's); links clang's LTO with
  `lld`, which `link.exe` cannot do; and leaves out `-lm`.
- **The C**: MSVC's three warnings about a correct program are off (C4100, C4189, C4702, each
  with its reason in `cbuild.rs`). Two things it warned of were fixed instead: an octal
  escape followed by a digit in a string literal (C4125), and temporaries that could take a
  local's name (C4456), which is a real hazard under every compiler.
- **CI**: the `windows` row sets `DZ_CC=clang`, the `msvc` row `DZ_CC=cl`, and Linux's
  clang++ pass runs the C test through clang as well. TCC is still in no CI row.

Not done: raylib's checkout fails to be renamed into the cache on the machine this was done
on (os error 32, a file held open, through the C++ build alike), so the three raylib examples
were built from a checkout put in a cache by hand. That is `dz_project`'s fetch, not the C
output.

## Where the code is

| What | Where |
|---|---|
| The C runtime, its natives, both halves | `crates/dz_c/src/runtime.rs` (`#if defined(_WIN32)`) |
| The C++ runtime's Windows halves, which they follow | `crates/dz_cpp/src/runtime.rs` (`#if defined(_WIN32)`) |
| The C build: flags, LTO, linking, the compiler chosen | `crates/dz/src/cbuild.rs` (`cmd`, `c_compiler`, `msvc_link`) |
| Finding Visual Studio's tools | `crates/dz/src/toolchain.rs` (`is_msvc`, `msvc_tool`) |
| The C run test | `crates/dz/tests/run.rs` (`c_backend_programs_produce_their_expected_output`, `c_compiler`) |
| Temporaries' names | `crates/dz_c/src/lower.rs` (`fresh`, `local_names`) |
| String literals | `crates/dz_c/src/lib.rs` (`string_literal`) |
| CI's Windows rows | `.github/workflows/ci.yml` (`windows`, `msvc`, `DZ_CC`) |
| The worker libraries the thread tests build | `tests/run/atomics/native`, `tests/run/mutex/native`, `tests/run/thread_statics/native` |
