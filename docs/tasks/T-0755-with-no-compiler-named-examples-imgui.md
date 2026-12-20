---
id: T-0755
title: With no compiler named, examples/imgui fails on Windows: libclang cannot read SDL 2's installed headers
milestone: M7b
status: open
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
