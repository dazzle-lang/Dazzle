---
id: T-0405
title: A C header is read as C++, so C that C++ refuses fails the import
milestone: M7b
status: open
kind: bug
area: interop
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 5 of its report.

**What it is.** `import` reads **every** header with libclang as C++ (`-x c++
-std=c++17`, `arguments` in `crates/dz_cppimport/src/clang.rs`). Since D-0145 a C header
is included by generated **C**, and C++ refuses C that C accepts. SDL2's `SDL_endian.h`, on
an MSVC target under clang, defines `_m_prefetch`:

```c
static __inline__ void __attribute__((__always_inline__, __nodebug__))
_m_prefetch(void *__P) { __builtin_prefetch(__P, 0, 3); }
```

`clang -x c++ -fsyntax-only` says "definition of builtin function '_m_prefetch'", an
error; `clang -x c` accepts it. So `import = ["SDL2/SDL.h"]` failed with DZ0702 though SDL2
itself had just built with the same clang. The agent's workaround was
`[cpp] defines = ["__PRFCHWINTRIN_H"]`, which skips the block.

**Why it matters.** Any C header C++ cannot read fails to import: a builtin redefined, an
inline function that assigns a `void*` without a cast (`int *p = malloc(n);`), `restrict`,
a designated initializer out of order, a compound literal C++ refuses, a field named `class`
or `new`. SDL2 is among the most used C libraries for games. It also seems to cause
[T-0404](T-0404-c-struct-with-no-name-its.md): in C++, an untagged struct takes its typedef's
name.

**Why it is this way.** The comment in `arguments` predates D-0145: "Parsed as C++, because
the generated C++ is what includes it". The output was C++ then. Since D-0146 only a C++
header needs C++, and `Header::cpp` already records whether a header looked like C++, by
asking C when C++ found C++ in it (`clang.rs`, after `typedef_named`).

**What it would take.** Compiler work only (`docs/log/`). Parse as C (`-x c -std=c11`)
unless the header is C++. Choosing which is the work: try C first and go on to C++ only when
C fails or the header shows C++ (a `.hpp`/`.hh`/`.hxx` name, a recipe with C++ sources, a
class, a namespace); or parse as C++ as now and parse again as C when the header turns out to
be C. The import cache's key must say which. A `tests/run` or importer test over a header
C++ refuses and C accepts (`int *p = malloc(4);` in a `static inline` function will do, and
defining a builtin) pins it. Check T-0020's target triple work does not assume C++.

## Where the code is

| What | Where |
|---|---|
| The arguments | `arguments`, `crates/dz_cppimport/src/clang.rs` |
| Whether a header is C++ | `Header::cpp`, `crates/dz_cppimport/src/lib.rs`; set in `clang.rs` after the walk |
| The cache key | `full_key`, `crates/dz_cppimport/src/disk.rs` |
