---
id: D-0145
title: C is Dazzle's foreign interface and its output, and C++ interop goes
status: decided
revised: r188 (D-0146)
---

> **Revised, 2026-12-05, by the user ([D-0146](D-0146-c-libraries-are-imported-through-generated.md), r188):**
> option 2. Output and foreign interface stay C, but C++ headers are imported again, through
> `extern "C"` wrappers `dz` generates and compiles. What follows is the decision as first made.

**Decided, 2026-12-02, by the user: option 1, spec §0.1, §15, §16, r187.** Raised 2026-12-01
by the user, who leaned towards it and had it measured first
([T-0338](../tasks/T-0338-c-backend-measured-against-c.md)).

**Decided.** Dazzle's output is C and its foreign interface is the C ABI (option 1 below).
C headers are imported as they are today; importing C++ headers (§15.3 overloads, §15.4
templates, §15.5 exporting to C++) goes, and a C++ library is reached through its C API.
**Dazzle has two backends, C and Cranelift** (the user, 2026-12-02). TCC is not a backend:
the C backend's output is built by any C compiler, clang, GCC, MSVC or TCC, with a fast one
such as TCC for development builds and an optimising one for release (the direction below).
Cranelift is part of the plan, for faster compile times and a JIT (hot reload), not only an
option for later ([T-0343](../tasks/T-0343-cranelift-backend-faster-builds-inside-dz.md)).
The C++ backend, `dz_cpp`, goes once `dz_c` builds every program it does
([T-0341](../tasks/T-0341-c-backend-builds-every-program-c.md),
[T-0342](../tasks/T-0342-c-only-output-c-backend-c.md)); until then 0.3's C++ output and
`import cpp` of C++ still work. The user's reasons, in their words: using Dazzle on a large
program, where you run, change and run again all day, the build times of generating C++ and
compiling it with clang were "simply not how I want the language to be"; and calling C++
libraries directly means Dazzle "loses its biggest strength", ties and automatic memory
placement, and its safety with them. Between a language that is light and safe and one that
works inside C++ projects directly, the user chose the first: most libraries already have C
APIs, and Dazzle keeps its easy interoperability with C. Option 2, C++ headers through
generated C wrappers, is not taken.

What follows is the question as it was put, and the measurements it was decided on.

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

**The prototype's first program, and the user's direction (2026-12-02).** T-0338's `dz_c`
builds `nbody` with the C++ build's output under clang, gcc and TCC. From clean, TCC compiles it
in 5.8 ms against 104 ms for clang++ with `std` cached (18×), and the build peaks at 55 MB
against 110 MB; T-0338 has the table. On those numbers the user set the direction, though the
decision stays open until `roguelike_frames` is measured:
- **Development builds go through TCC**, for their compile speed and memory.
- **How fast a development build runs is not a criterion**: it is for the edit loop, not for
  shipping. It has to be fast enough to play, and the user expects unoptimised Dazzle to stay
  faster than what games are commonly written in (Unity's C#, Java), so this is not a worry.
- **Release builds are C through clang.** So Dazzle's output is C, and `dz_cpp` goes once
  `dz_c` covers what it does (options 1 or 2 above; which of them is still open, as is when
  C++ headers stop being importable).
- **Cranelift is still wanted later**, beside TCC rather than instead of it: development builds
  that run faster than TCC's code, since it allocates registers and optimises a little; a JIT
  for hot reload; and building inside `dz`, with no C text written or parsed. It would not
  build much faster than TCC, whose compile is already 6 ms of `nbody`'s 71 ms, most of the rest
  being Dazzle's front end.

**`roguelike_frames` measured (T-0338's step 3, 2026-12-02).** The C build gives the C++
build's output under clang, gcc and TCC, and is laid out as the C++ one (a file per module and
one of its instances), so the two compile the same functions. A one-function edit of the game
module, whole build, median of seven:

| build | edit | of it compiling the module | peak |
|---|---|---|---|
| C++, clang++ `-O0 -g` (today's debug build) | 883 ms | 607 ms | 162 MB |
| C, clang `-O0 -g` | 511 ms | 234 ms | 124 MB |
| C, clang `-O0 -g0` | 441 ms | 164 ms | 110 MB |
| C, TCC `-gdwarf` | 263 ms | 14 ms | 103 MB |

- **C through clang compiles the module 2.6 times faster than C++**, not the 20–30% step 0
  estimated from sqlite: Dazzle's C is half the text of its C++ and has no templates. So C
  output pays for itself in release builds' compile time too, not only through TCC.
- **TCC compiles it 50 times faster than clang++** (12 ms against 609 ms alone on one core,
  13 MB against 161 MB). The edit then costs 263 ms, 245 ms of it Dazzle's own front end, so
  the edit loop's next gain is in `dz`, not the C compiler, and Cranelift could gain little
  build time over TCC.
- gdb debugs both C builds by Dazzle line, TCC's included; T-0338 lists the one gap.

The prototype is not complete: it refuses some of the language and gets some programs wrong
(T-0338's limits), none of which changes these numbers, since `roguelike_frames` uses none of
it. What is left to decide is the options above (1 or 2) and when `dz_cpp` goes.
