---
id: T-1586
title: A C parameter written as an array of no length is left out of the import
milestone: M10
status: done
kind: bug
area: interop
filed: 2026-12-30
---

`int run(int argc, char *argv[]);` was left out of an import, "an array whose length C does not say", and so was every function with a parameter `T v[]`. In C that is a pointer, `T *v`, and
§15.2 says so: "One with no length, `float v[]`, is a pointer". Found by calling `SDL_EnterAppMainCallbacks`, whose `argv` is one.

libclang gives a parameter the type it is written with, an array, where the function's canonical type has the pointer. A callback's parameter was already read from there; a function's was not. It is a pointer to the element as written now, so that `size_t v[]` is `^mut usize`.

| Where | |
|---|---|
| `parameters` in `crates/dz_cppimport/src/clang/functions.rs` | a function's parameters |
| `pointer` in `crates/dz_cppimport/src/clang/types.rs` | what a pointer to a C type is in Dazzle |

Tests: `tests/run/c_array_params`, on clang, GCC and MSVC.
