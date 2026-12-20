---
id: T-0742
title: ImGui's SDL2 and OpenGL 3 backends, dazzle-lang/imgui-sdl2 and imgui-opengl3
milestone: M7b
status: open
kind: feature
area: interop
---

The two backends a program on SDL2 needs to show ImGui (T-0741's split, the user's call
2026-12-20), each a repository and a binding of its own over ImGui's own backend source:

- **`dazzle-lang/imgui-sdl2`**: `backends/imgui_impl_sdl2.cpp`, built against the SDL the
  `sdl2` binding builds (`uses`, as raygui's recipe uses raylib's). It depends on `imgui`
  and `sdl2`, both `pub`, and takes an `sdl::Window` and `sdl::GLContext` and SDL's events
  as the `sdl2` binding spells them.
- **`dazzle-lang/imgui-opengl3`**: `backends/imgui_impl_opengl3.cpp`, which loads the GL
  functions it needs itself. It depends on `imgui` alone, so a program on another platform
  backend can use it.

Done when each checks with nothing awaiting review, has README, CI, `v0.1.0`, published,
and an example here (an SDL2 window with an ImGui panel drawn by OpenGL 3) builds on all
three in `every_example_builds`.

## Where the code is

| What | Where |
|---|---|
| the bindings | `../imgui-sdl2`, `../imgui-opengl3` (`dazzle-lang/…`) |
| what they sit on | T-0740 (`../sdl2`), T-0741 (`../imgui`) |
| the same backends on SDL3 today | `examples/sdl3/src/ui.dz`, `examples/sdl3/dazzle.toml` |
