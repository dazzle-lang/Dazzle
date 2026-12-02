---
id: D-0145
title: C is Dazzle's foreign interface and its output, and C++ interop goes
status: open
---

**Open, raised 2026-12-01 by the user**, who leans towards it and wants it measured first
([T-0338](../tasks/T-0338-c-backend-measured-against-c.md)).

**The question.** Dazzle compiles to C++17 and imports C++ headers (`import cpp`, spec §15,
§16). The user finds the result heavy for a language whose main use is games: builds, tests and
`dz` itself are slow and use a lot of memory, and the goal is compile times and lightness like
Odin's or Jai's. Should Dazzle's foreign interface be the C ABI alone, and its output C, which
frees the backend (C compiled by a fast C compiler such as TCC for debug builds, Cranelift or a
JIT later)?

**Why the user leans to it.** Using a C++ library like EnTT from Dazzle would put Dazzle code
under C++'s rules, with no ties and no placement across the boundary, which is where the
interesting code is; a C library's API is functions and plain data, a narrow boundary recipes
already describe. C and C++ libraries are treated alike, as C: a C++ library is reached through
its C API, as from Odin, Jai or Zig. The people waiting for Carbon want deep two-way interop
with existing C++ codebases, which Dazzle cannot give without carrying C++'s weight.

**What it would change** (inventory, 2026-12-02):

- **The language:** only `import cpp` of C++ (§15.3 overloads, §15.4 templates, §15.5 exporting
  to C++). C headers stay. The language otherwise stays as it is: reflection is a generated type
  table, not C++'s RTTI (the build uses `-fno-rtti`, `-fno-exceptions`); generics are made
  concrete by Dazzle (`dz_mono`); trait objects already carry Dazzle's own table pointer.
- **What uses C++ today:** the ImGui part of `examples/sdl3`; `tests/run/cppinterop`; and
  `tests/run/atomics`, `mutex` and `thread_statics`, whose worker code is C++ and could be C.
  Every other library (raylib, SDL, RGFW, sokol, stb, miniaudio, Box2D) is C, though every
  foreign dependency is spelled `cpp = "…"` in a manifest.
- **The compiler:** `dz_cpp` (the emitter and the runtime shim in `runtime.rs`), `dz_cppimport`
  (C++ parts), the C++ flags and invariant 7, M21 (MSVC compiles C as well).
- **Identity:** "a replacement for C++, compiling to standard C++17" in CLAUDE.md, the README,
  spec §0 and §16, and the website's comparison pages.

**Options.** (1) C only: foreign interface and output, `import cpp` of C++ removed. (2) C output,
C++ headers still reachable through generated C wrappers (templates by an explicit list). (3)
Keep C++ as one backend and add C beside it. The decision waits on T-0338's numbers.
