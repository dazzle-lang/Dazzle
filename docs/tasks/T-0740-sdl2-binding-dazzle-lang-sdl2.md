---
id: T-0740
title: SDL2's binding, dazzle-lang/sdl2
milestone: M7b
status: done
kind: feature
area: interop
---

**The user's call (2026-12-20):** bindings for SDL2 and Dear ImGui, as raylib and cgltf have
them. SDL2, not SDL3, which `examples/sdl3` already imports straight from its header; the
user chose SDL2 knowing SDL3 is the one still developed.

A repository of its own, `dazzle-lang/sdl2`, as `dazzle-lang/raylib` is (T-0691, D-0173):
SDL 2.32.10 built from its source by its own CMake, as `examples/sdl3` builds SDL3, the
private dependency `native`; the first draft written by `dz bind`, then reviewed until `dz
check` in it lists nothing awaiting review. Programs write `sdl = { git =
"https://github.com/dazzle-lang/sdl2", version = "0.1.0" }`.

What T-0732 found wrong with raylib's binding is not repeated here:

- **One way to do each thing.** Nothing is in `sdl::` twice under two names.
- **Every handle is a type of its own that owns it**: `Window`, `Renderer`, `Texture`,
  `Surface`, `GLContext`, `GameController`, `Joystick`, `AudioDevice`, `Cursor`, each
  move-only with a `drop` that calls SDL's destroy or free, so none is used after it is
  freed or freed twice. One SDL lends and does not free (`SDL_GetWindowSurface`'s surface)
  is a view tied to what lends it.
- **A create or load that can fail is fallible** (`!-> T`), its error `SDL_GetError()`'s
  text: `SDL_CreateWindow`, `SDL_CreateRenderer`, `SDL_GL_CreateContext`, `SDL_LoadBMP`,
  `SDL_Init`. A null handle is never what a program gets.
- **Counts and indices are `usize`** where Dazzle's loops and lists meet them.

Done when the binding checks with nothing awaiting review, has tests of its own, a README
(how to depend on it, an example, how to regenerate with `dz bind`), CI, is tagged `v0.1.0`
and published; an example here builds on it in `every_example_builds`; a test here holds it
to `dz check` and `dz test` as `the_raylib_binding_checks_and_passes_its_tests` does raylib's;
and the site's interop pages name it.

## Done (2026-12-20)

`dazzle-lang/sdl2` is published, 45 tests, green on all four CI rows at each tag:

- **`v0.1.0`**, the binding as the task asks.
- **`v0.2.0`** (`49033c6`): its points are `std`'s vectors (spec r297: `SDL_FPoint` is
  `Vec2`, `SDL_Point` is `Vec2i`), and every slice goes to SDL uncopied, which
  `layouts_are_sdl_s` holds.
- **`v0.2.1`** (`2e9557c`): SDL pinned at `release-2.32.x`'s `dcc72b43`, 7 commits past
  2.32.10, with no release of its own yet (the user's call, over the branch's tip or a
  workaround in imgui-sdl2). At 2.32.10, `SDL_endian.h` defines `_m_prefetch`, a builtin
  of a recent Clang, so on Windows a C++ source that includes `SDL.h`, as ImGui's SDL 2
  backend does, did not compile (libsdl-org/SDL#13952). Its headers differ from 2.32.10's
  only there and in `SDL_version.h`.

Here, `examples/imgui` builds on 0.2.1 (T-0742), and
`the_sdl2_binding_checks_and_passes_its_tests` holds the binding to `dz check` and `dz
test` at the commit that example pins, its tests on SDL's `dummy` video driver. The site's
C and C++ interop page names it beside raylib's and cgltf's, with ImGui's bindings, and
the status page names the example.

## Where the code is

| What | Where |
|---|---|
| the binding | `https://github.com/dazzle-lang/sdl2`, checked out beside this one as `../sdl2` |
| its test here | `crates/dz/tests/run.rs`, `the_sdl2_binding_checks_and_passes_its_tests` |
| the site's page | `../dazzle-lang.github.io`, `src/content/docs/tour/cpp-interop.md` |
| the generator | `crates/dz/src/bind.rs` (T-0679, T-0682) |
| SDL built by its CMake, the recipe it started from | `examples/sdl3/dazzle.toml`, `[cpp.libs.sdl3]` |
| the binding it copies the shape of | `../raylib` (`dazzle-lang/raylib`), its README and manifest |
