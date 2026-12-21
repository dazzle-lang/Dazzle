---
id: T-0768
title: On Windows, which system compiler dz takes when none is named and MinGW's cc comes first
milestone: M7b
status: open
kind: design
area: interop
---

Found 2026-12-21 with T-0755. A question for the user, since §16.5 states the order.

With no compiler named, an optimised build, and a debug build of a project the bundled TCC
cannot build, take "the first of `cc`, `clang` and `gcc` on the path, then the native MSVC
toolset on Windows". On a Windows with MSYS2 first on the path, `cc` is MinGW's GCC. `dz`
reads every C header with Microsoft's where the Windows SDK is installed, so the program is
compiled against one C library and checked against another. Mostly the two agree. Where they
do not, a library's headers set up by CMake for one cannot be read with the other:
`examples/imgui` is refused (DZ0702, which since T-0755 says why and what to name).

The options:

1. **On Windows, where Microsoft's headers are read, pass over a MinGW compiler when `clang`
   or `cl` is there.** `examples/imgui` then builds with nothing named, and the headers read
   are those compiled against. A machine whose programs are built by MinGW's GCC today would
   change compiler, unless it names one. A MinGW compiler is still taken where it is the only
   one. Recommended.
2. **Read headers as the chosen compiler does** (T-0663, open as a deferral): `--target=x86_64-w64-windows-gnu` and
   MinGW's folders for a MinGW compiler, as is done for the bundled TCC (T-0347). This also
   covers `--cc gcc`, which option 1 does not. More work: the importer has to be told the
   compiler, by the language server too, and `std` would be checked against another set of
   headers on the same machine.
3. **Leave it**, with DZ0702's new help.

## Where the code is

| What | Where |
|---|---|
| the order | `crates/dz/src/cbuild.rs`, `system_c_compiler`; spec §16.5 |
| whether a compiler is MinGW's | `crates/dz/src/build.rs`, `is_mingw` |
| the headers libclang reads | `crates/dz_cppimport/src/clang.rs`, `arguments`, `reads_microsoft_headers` |
