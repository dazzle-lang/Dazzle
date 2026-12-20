---
id: T-0740
title: SDL2's binding, dazzle-lang/sdl2
milestone: M7b
status: open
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

## Where it stands (2026-12-20)

`dazzle-lang/sdl2` is published. `v0.1.0` is tagged (green on all four CI rows). `0.2.0`,
pushed as `49033c6`, makes its points `std`'s vectors (spec r297: `SDL_FPoint` is `Vec2`,
`SDL_Point` is `Vec2i`) and hands every slice to SDL uncopied, which `layouts_are_sdl_s`
holds; it is **not tagged yet**: tag `v0.2.0` once its CI run (50570428658) is green on all
four rows (`gh run list -R dazzle-lang/sdl2`), `git -C ../sdl2 tag -a v0.2.0 -m "…" && git
-C ../sdl2 push origin v0.2.0`. `examples/imgui` depends on `0.2.0`.

The Dazzle side of T-0740 to T-0742 is written and committed on the local branch
`imgui-example` of the checkout at `~/Documents/rustprojects/Dazzle` (not pushed):
`examples/imgui` (an SDL 2 window, ImGui's demo and a panel, drawn by OpenGL 3, with its
README, screenshot and a row in `examples/README.md`) and, in `crates/dz/tests/run.rs`,
`the_sdl2_binding_checks_and_passes_its_tests` and `the_imgui_binding_checks_and_passes_its_tests`
beside raylib's, through a helper `binding_checks_and_passes_its_tests`. It is off `master`
because the example fetches the bindings at versions not tagged yet, so `every_example_builds`
would fail there. Once the tags below exist: `git switch imgui-example && git rebase master`,
`dz fetch examples/imgui` (which writes its `dazzle.lock`, to commit), `cargo test -p dz
--test run --no-fail-fast` (`every_example_builds` and the two binding tests), then put each
task's part in its own commit on `master`, with its log entry in `docs/log/m7.md`.
The example was run by hand on Linux, on the real display: it draws at 60 fps, a slider
drags, a header opens and Escape quits with every backend dropped in order.

Left for this task after that: the site's interop pages name the binding
(`../dazzle-lang.github.io`, `src/content/docs/tour/cpp-interop.md`, beside raylib's and
cgltf's, and `project/status.md`), by the site's own `CLAUDE.md`. That checkout's `master`
has an unpushed commit of 2026-12-16, "The tour: arguments by name", and is four commits
behind origin, its content not on origin: ask the user whether to rebase it onto origin
before writing there.

## Where the code is

| What | Where |
|---|---|
| the binding | `https://github.com/dazzle-lang/sdl2`, checked out beside this one as `../sdl2` |
| the generator | `crates/dz/src/bind.rs` (T-0679, T-0682) |
| SDL built by its CMake, the recipe to start from | `examples/sdl3/dazzle.toml`, `[cpp.libs.sdl3]` |
| the binding to copy the shape of | `../raylib` (`dazzle-lang/raylib`), its README and manifest |
