---
id: T-0998
title: A debug build on Linux of a program over a header-only C++ library does not link
milestone: M7b
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

CI's Linux row, 2026-12-24, in its "Bundled TCC" step. `foreign_nested`, `foreign_numbers` and
`foreign_grids` import a C++ header and have no C++ source of their own:

```
error: the linker could not find something the program calls
dz_rt.c:1985: undefined reference to `__atomic_fetch_add_8'
```

The bundled TCC built the program's C and `clang++` linked it with the C++ wrappers. TCC's objects call
helpers of its own `libtcc1.a`, which only TCC links. T-0898 fixed the same on Windows, and left the others
as they were because their linkers read TCC's objects; it had no program to try that with.

**Fixed**: a C++ header rules TCC out everywhere, and the system's compiler builds the whole program and
says so, as with C++ sources. `the_bundled_tcc_builds_every_c_program` holds the three programs to it.

CI's MSVC row was red the same day for a test alone: `mingw_gives_way_for_a_value_aligned_past_16` cleared
the compiler CI names and not its flags, so clang was handed `cl`'s `/WX`.

## Where the code is

| What | Where |
|---|---|
| Whether TCC can build it | `crates/dz/src/cbuild.rs`, `beyond_tcc` |
