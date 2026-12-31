---
id: T-1061
title: Cranelift backend: calls into C libraries
milestone: none
status: done
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

**Done, on Windows x64**, where the backend runs so far (T-1064 is the other systems). A program that
uses C or C++ libraries builds through Cranelift: every program of `tests/run`, and all 13 of
`examples/`, raylib, SDL3, Box2D, Dear ImGui and Jolt among them.

- **Types and prototypes** are from what `dz_cppimport` read, looked up by C's name as they are met. A
  struct is laid out as libclang says; a C++ class as the mirror the C backend writes says, so the
  reader took bit fields, structs with no name and `#pragma pack`.
- **What only C can say is asked of C**: a small file over the headers, which the bundled TCC compiles
  into `build/clif/obj/foreign.o`, has a pointer to each function the program calls (it may be `static
  inline`, or in a DLL), says where each variable is, and writes the value of each macro with a type of
  its own (`RAYWHITE`). It also holds every layout used to the header's, so that the two never differ
  unseen. It is compiled again only when its text, its command or a header changes.
- **`...`**: the one argument the compiler ever writes there is a text (spec §15.2), a pointer, which
  Windows passes as any other. A float would need both kinds of register, and is refused.
- **The libraries** are built as a debug build through C has them: by the bundled TCC, or into DLLs by the
  system's compiler for C++, CMake or a C++ header. A program cannot be built where that compiler
  is MinGW's, whose C runtime may be another, and says so.

## Tests

`crates/dz/tests/cranelift.rs`, whose `REFUSED` is gone, and `dz_clif`'s `types.rs` for bit fields on both
systems, whose places are GCC's. By hand, on 2026-12-30 and 31:

- the 13 programs of `tests/c_soundness`;
- 60 structs of random fields given to C, handed back, and handed to a callback, among up to nine other
  arguments: the same numbers through C by TCC and by `cl`, and through Cranelift with the library
  by TCC and by clang;
- a scene drawn by raylib in a hidden window, and the ray tracer of `examples/stb` with a fixed seed:
  the same image, byte for byte, through both backends, debug and release. The ray tracer's
  debug build renders in 3.9 s through Cranelift and 16.0 s through TCC; its release build in 2.2 s and,
  through clang, 0.7 s.

## Where the code is

| What | Where |
|---|---|
| Types, functions, variables and macros of C headers, and the C file over them | `crates/dz_clif/src/foreign.rs` |
| Bit fields, and structs with no name, laid out | `Types::define` in `crates/dz_clif/src/types.rs` |
| Where each is read and written | `Lower::field`, `Lower::global` in `crates/dz_clif/src/lower.rs` |
| The libraries built, the wrappers, the DLLs, the link | `foreign` and `build` in `crates/dz/src/clif.rs` |
