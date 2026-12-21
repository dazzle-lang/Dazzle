---
id: T-0755
title: With no compiler named, examples/imgui fails on Windows: libclang cannot read SDL 2's installed headers
milestone: M7b
status: done
kind: bug
area: interop
---

Found 2026-12-20 by CI's `windows` row, the "Bundled TCC" step of run 50646210124 (master at
`bd827232`). That step builds every example with no compiler named (`DZ_CC=""`), as a
self-contained install of `dz` does on a machine with no compiler of its own named (T-0720).
`examples/imgui` (T-0742) failed:

```
building sdl2 with CMake (Debug): the first build of a library can take minutes; ...
error[DZ0702]: cannot import `SDL.h`
  = note: .../build/cmake/sdl2/Debug/install/include/SDL2\SDL_stdinc.h:65:11: fatal error: 'strings.h' file not found
```

`SDL_stdinc.h` includes `strings.h` only where SDL's CMake configure found one
(`HAVE_STRINGS_H` in the installed `SDL_config.h`). So the compiler CMake configured SDL with
had `strings.h`, and libclang, reading the installed headers to import them, did not: the two
disagree about the system headers. A CMake recipe is built with `cmake_compilers`
(`crates/dz/src/cbuild.rs`), which with no compiler named is `system_c_compiler()`. Which
compiler that was on the runner, and which headers libclang read, the log does not say.

The same example builds in the row's Test step, where CI names the compilers. A user of a
release on Windows, with no compiler named and another C compiler first on the `PATH`, would
hit the same refusal: valid code refused, so a bug.

The test that found it, `the_bundled_tcc_builds_every_c_example`, meant to skip every
project whose libraries TCC cannot build, but looked for CMake and C++ recipes in the
example's own manifest only; `imgui`'s are its dependencies'. It now reads the dependencies'
manifests too (`beyond_tcc`, `needs_cmake` in `crates/dz/tests/run.rs`), so it skips `imgui`
as it means to, and no longer shows this. What is left is the refusal itself.

Done when, on Windows with no compiler named, `dz build examples/imgui` builds, or refuses
with a diagnostic that says which compiler configured SDL and which headers the import read,
and how to name one; with a test that runs it so on the `windows` row.

## Where the code is

| What | Where |
|---|---|
| the compilers a CMake recipe is built with | `crates/dz/src/cbuild.rs` `cmake_compilers`, `system_c_compiler` |
| the bundled TCC, and when a project is beyond it | `crates/dz/src/cbuild.rs` `c_compiler`, `beyond_tcc` |
| the importer, and the system headers it reads | `crates/dz_cppimport` |
| the CI step | `.github/workflows/ci.yml`, "Bundled TCC" |
| the test | `crates/dz/tests/run.rs` `the_bundled_tcc_builds_every_c_example` |

## Done (2026-12-21)

**The cause.** The first of `cc`, `clang` and `gcc` on the path (§16.5) was MinGW's `cc`, so
CMake set SDL up for MinGW's C library, and libclang read the installed header with
Microsoft's. Reproduced on Windows 10 with MSYS2's GCC 13, LLVM 21 and Visual Studio, with the
same error at the same line as CI's.

**The fix** is the second of the two ways above: DZ0702 says which compiler CMake set the
library up for, that Microsoft's headers read it, and to name `clang` or `cl`. Both were tried
on that machine. With `--cc clang` SDL's header is read, and the build then stops in the C++
wrappers, since its Visual Studio 18 wants Clang 22 or newer and its LLVM is 21. With `--cc cl` SDL and the C libraries build, and then a C++ wrapper's compile cannot
open its own source, a different one each run, which is there afterwards: not understood.
`cl` first failed in CMake, which `dz` gave `cl.exe`'s path with backslashes and CMake 3.23
read as escapes: compilers are passed with forward slashes now. The test is
`a_header_set_up_for_another_compiler_says_which`, with `gcc` named, since what `cc` is
differs between machines; it skips where there is no MinGW GCC or no Windows SDK.

`dz build examples/imgui` with nothing named is still refused there. Making it build means
changing §16.5's order, which is the user's call: T-0768.

**Corrected the same day (T-0768).** That machine could build it all along: Visual Studio 18
installs a clang of its own, 22.1.3, which is not on the path and was missed here. `dz` finds
it now, so the example builds with nothing named, and DZ0702's help says to name none.
