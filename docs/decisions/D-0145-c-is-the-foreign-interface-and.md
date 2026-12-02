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

**First numbers** (T-0338's step 0, 2026-12-02, estimates until its prototype measures Dazzle's
own output):
- **Through clang, C gains about 20–30% over the C++ build.** Code generation does not shrink
  because the input is C. That is about what dropping debug info from the C++ build saves.
- **Through TCC, C compiles about 23 times faster than through clang `-O0 -g`, with a
  twentieth of the memory** (sqlite: 0.058 s against 1.31 s). The code it makes runs as fast as
  clang `-O0`'s (0.50 s against 0.49 s; `-O2` 0.19 s). A one-function edit of the roguelike
  would go from 1.09 s to about 0.35 s, most of it then Dazzle's own front end.

**Other backends, discussed with the user 2026-12-02.** None of them replaces C output; at most
they sit beside it. All three need the lowering a C backend makes anyway: drops written out,
temporaries named, every type concrete. T-0338 builds that lowering as data, so each stays
possible.
- **Cranelift.** For it: it allocates registers and optimises a little, so a debug build should
  run noticeably faster than at `-O0`; it runs inside `dz`; it has a JIT mode. Against it:
  - passing a struct by value to a C library is Dazzle's to implement, since Cranelift leaves
    the C calling convention for aggregates to its user;
  - macros and `static inline` functions in C headers still need a C compiler;
  - its DWARF is weaker than clang's;
  - it targets x86-64, aarch64, riscv64 and s390x only, so not consoles (whose SDKs take C or
    C++ through their own toolchains) or 32-bit embedded, and C output stays for shipping;
  - it is a large Rust dependency, which makes `dz` itself heavier to build.

  It is slower to compile than TCC (rustc's Cranelift backend generates code several times
  faster than LLVM at `-O0`, by recollection, not measured here). Its case is run-time speed: if
  T-0338 finds a TCC build of `roguelike_frames` too slow to play, that is the evidence for it.
- **A JIT.** What games want from one is hot reload: the game's code built as a shared library
  and reloaded while the host keeps its state. That needs `dz` to build shared libraries (it
  builds only executables today), and works with any backend; TCC would rebuild one in tens of
  milliseconds. To load straight into memory, libtcc compiles C into memory, so it comes almost
  free with C output. It is LGPL, so it would ship as a separate shared library, not be linked
  into `dz`.
- **An interpreter.** Too slow to run a game in (commonly an order of magnitude or more slower
  than `-O0` code), and calling C libraries from it needs generated trampolines. Its use would
  be running code at compile time, like Jai's `#run`, which is a question for the language, not
  a backend for the edit loop.
