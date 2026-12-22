---
id: T-0783
title: On Linux, a debug build with a CMake or C++ library compiles the Dazzle code with TCC
milestone: M15
status: open
kind: feature
area: tooling
---

T-0779 did this on Windows, where each library is a DLL. On Linux a project with a CMake library or
C++ sources is still built by the system's compiler throughout, so an edit waits for it.

TCC's objects are the system's own format there, so DLLs may not be needed: TCC compiles Dazzle's
C, and the system's compiler links it with the libraries as it does now. Measure that link first; if
it is most of an edit, make each library a shared object as `dlls.rs` does. macOS has no bundled TCC.

## Where the code is

| What | Where |
|---|---|
| which compiler builds what | `crates/dz/src/cbuild.rs`, `c_compiler`, `Chosen` |
| the Windows half | `crates/dz/src/dlls.rs` |
