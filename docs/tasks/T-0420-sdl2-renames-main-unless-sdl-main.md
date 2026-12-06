---
id: T-0420
title: SDL2 renames main unless SDL_MAIN_HANDLED is defined, and nothing says so
milestone: M7b
status: done
kind: feature
area: interop
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 13 of its report.

**What it is.** SDL2's `SDL.h` includes `SDL_main.h`, which `#define`s `main` to `SDL_main`
unless `SDL_MAIN_HANDLED` is defined; a program that defines it must then call
`SDL_SetMainReady()` before `SDL_Init`. A Dazzle program's `main` is generated C, so it is
renamed at once, and the link fails or SDL refuses to start. SDL3 does not do this unless
`SDL_main.h` is included.

**What it would take.** Docs only, preferably: the recipe for SDL2 written out somewhere an
agent finds it (the primer's C section, or an example's `dazzle.toml` comment), with
`[cpp] defines = ["SDL_MAIN_HANDLED"]` and the `SDL_SetMainReady()` call. `dz` should not
know about SDL2. A generic guard is possible (the C file with the entry point `#undef`s
`main` after its includes), but it would skip what `SDL_main` does on some platforms, so it
is not recommended.

**Done (2026-12-06), docs only.** The primer's C section, which `write-a-program.md` sends an
agent to before it writes anything, says it beside the SDL3 recipe: `[cpp] defines =
["SDL_MAIN_HANDLED"]` and `SDL_SetMainReady()` before `SDL_Init`, and that SDL3 renames
`main` only where `SDL_main.h` is included. `dz` knows nothing of SDL2.
