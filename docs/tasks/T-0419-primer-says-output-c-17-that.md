---
id: T-0419
title: The primer says the output is C++17, that Dazzle calls C only, and that dz builds libraries with no CMake
milestone: M20
status: done
kind: bug
area: llm-tooling
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 16 of its report.

**What it is.** `docs/primer.md`, which `dz doc` serves and an agent reads first:

- line 3: "0.3 compiles to C++17; from 0.4 it compiles through a C backend …, and calls C
  libraries only (D-0145)". `master` compiles to C already, and C++ libraries are reached
  through generated C wrappers (D-0146), as `examples/sdl3`'s Dear ImGui shows;
- the "C and C++" section: "`dz` builds it from source, with no CMake (spec §15)", though
  D-0090 added `cmake` recipes, which SDL needs;
- `README.md` around line 281 says "with no CMake" too.

The agent also saw `examples/sdl3`'s old `build/bin/` beside the new `build/c/bin/`, which
is a leftover in a checkout, not the docs.

**What it would take.** Docs only: say what `master` does now and what 0.3 did, mention
`cmake` recipes beside source ones, and C++ through wrappers. Then the website's hand-written
pages under `/next/` (the tour and start pages in `../dazzle-lang.github.io`), by that
repository's rules. Search the primer for other C++-era claims while there.

## Where the code is

| What | Where |
|---|---|
| The primer, served by `dz doc primer` and written into a project by `dz new --agent` | `docs/primer.md`: its opening paragraph, the command table, "C and C++" |
| The agent's guide | `docs/agents/write-a-program.md`, "A window and drawing" |
| The README | "Dazzle is changing direction", the raylib paragraph, "0.4 is being built" |
| The website | `../dazzle-lang.github.io/src/content/docs/start/why-dazzle.md`; the tour's `cpp-interop.md` already said what `master` does |

**Done 2026-12-06.** The primer says the output is C (0.3's C++17 named as the past),
C++ headers through generated wrappers (D-0146), and a `cmake` recipe beside a source one,
with SDL's as the example; the guide and the README the same. The README's "from 0.4, a C
compiler is enough" is right as it stands, since 0.3 is the release. On the site only
`why-dazzle` still said `dz` writes C++17.
