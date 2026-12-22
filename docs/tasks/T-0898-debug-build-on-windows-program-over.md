---
id: T-0898
title: A debug build on Windows of a program over a header-only C++ library does not link
milestone: M7b
status: done
kind: bug
area: codegen
---

Found 2026-12-22 writing the tests of T-0823. A C++ library with no source of its own (a class
in a `.hpp`, `sources` left out) does not build on Windows with nothing named:

```
error: the linker could not find something the program calls
clang++: error: linker command failed with exit code 1136
```

`beyond_tcc` asked only whether a library has C++ *sources*. So the bundled TCC was taken for the
whole program, and the wrappers over the header, which are C++, were linked beside TCC's ELF
objects by `clang++`, through `link.exe`, which cannot read them. Every C++ fixture in
`tests/run/` has a `.cpp`, so nothing saw it.

`system_c_compiler` asked the same, so an optimised build took MinGW's `cc` where it is first on
the path, with headers read as Microsoft's (T-0768).

## Where the code is

| What | Where |
|---|---|
| whether TCC can build it | `crates/dz/src/cbuild.rs`, `beyond_tcc` |
| the system's compiler | the same file, `system_c_compiler` |
| a C++ header the program imports | the same file, `cpp_header` |

**Done** (2026-12-22, r327): both ask `cpp_header` too, `beyond_tcc` on Windows alone. Elsewhere
TCC's objects are ones the system's linker reads, and such a program is built as it was.
`a_cpp_library_that_is_only_a_header_builds` in `crates/dz/tests/run.rs`, debug and release.
