---
id: T-0352
title: C++ libraries through a generated C wrapper
milestone: none
status: open
kind: feature
area: interop
---

**What it is.** Once [T-0342](T-0342-c-only-output-c-backend-c.md) has removed the C++
backend, Dazzle's output and foreign interface are C ([D-0145](../decisions/D-0145-c-is-the-foreign-interface-and.md)),
and a program cannot use a C++ library's classes, overloads or templates. The user's
direction (2026-12-05): C++ support comes back as a **code generator that writes a C
wrapper over a C++ library**: `extern "C"` functions over its classes and methods, compiled
by a C++ compiler into the library's objects, which the C output then calls as it calls any
C library. The design is the user's call.

**Until then (the user's call, 2026-12-05):** the projects that use C++ are left as they are
and skipped, not ported: `examples/sdl3`'s Dear ImGui panel and `tests/run/cppinterop`. A
vendored library whose *sources* are C++ but whose imported header is C still builds, as
`tests/bench`'s baseline does: the C build compiles its `.cpp` files with the C compiler's
C++ driver and links through it. `dz_cppimport`'s C++ parsing (classes, overloads,
templates, spec §15.3–§15.5) is kept as it is, unused, for this task to build on.

**Where the code is**

| What | Where |
|---|---|
| Header import, C and C++ | `crates/dz_cppimport/src/` |
| The C build, which compiles and links a library's sources | `crates/dz/src/cbuild.rs`, `crates/dz/src/native.rs` |
| The projects waiting for it | `examples/sdl3`, `tests/run/cppinterop` |
