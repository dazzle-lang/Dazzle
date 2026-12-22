---
id: T-0772
title: With --cc cl beside another C++ compiler, CMake runs without the environment of cl.exe
milestone: M7b
status: done
kind: bug
area: interop
---

Found 2026-12-21 by CI's `windows` row on `070de3d7`, whose new test builds a CMake library
with `--cc cl` (T-0755). CMake could not link its first test program:

```
RC Pass 1: command "rc /fo ..." failed: no such file or directory
```

With `cl.exe`, CMake links through the Windows SDK's `rc.exe` and `mt.exe`, and finds them on
the path, which outside a Developer Prompt is the one `dz` gives it from `find-msvc-tools`.

## Where the code is

| What | Where |
|---|---|
| CMake's environment | `crates/dz/src/toolchain.rs`, `environment`, `cmake_command` |
| the compilers a CMake library is built with | `crates/dz/src/native.rs`, `cbuild::cmake_compilers` |

## Done (2026-12-22)

The first fix, of 2026-12-21, took the newest SDK on the runner to have no tools and looked for
an older one's. That was a guess, and CI failed the same way. The cause is that the row sets
`DZ_CXX=clang++`: `dz` gave CMake the environment of the C++ compiler alone, so with `--cc cl`
beside it CMake had none of `cl.exe`'s. It has it now where either compiler is `cl.exe`, and the
first fix is gone. With `DZ_CC=clang DZ_CXX=clang++`, `dz check --cc cl tests/run/cmake` failed as
CI did, and passes.
