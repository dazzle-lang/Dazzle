---
id: T-0742
title: ImGui's SDL2 and OpenGL 3 backends, dazzle-lang/imgui-sdl2 and imgui-opengl3
milestone: M7b
status: done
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

## Done (2026-12-20)

- **`dazzle-lang/imgui-opengl3`** `v0.1.0`: `Renderer`, a test that builds and links the
  backend, README, CI, on `imgui` 0.1.0, green on all four rows.
- **`dazzle-lang/imgui-sdl2`** `v0.1.0` (`d716f84`): `Platform` (`for_opengl`,
  `for_other`, `new_frame`, `process_event`, `poll_event`, gamepad and mouse-capture
  modes), a test on SDL's dummy driver, README, CI (which also runs `examples/opengl3`
  five frames under Xvfb on Linux), and that example. Its first CI run failed on both
  Windows rows, for two reasons found and fixed on the way:
  - msvc, "LNK1104: cannot open file 'SDL2-static.lib'": dz's response file lost
    `cl.exe`'s `/link` (T-0752, two tries).
  - windows (Clang), "definition of builtin function '_m_prefetch'": SDL 2.32.10's
    `SDL_endian.h` defines what a recent Clang has as a builtin, an error in C++, and
    ImGui's SDL 2 backend is the first C++ to include `SDL.h`. The user chose to pin SDL
    at `release-2.32.x`'s `dcc72b43`, its fix, 7 commits past 2.32.10 with no release of
    its own: sdl2 0.2.1 (T-0740). imgui-sdl2 is on it, green on all four rows (run
    50631040683).
- **`examples/imgui`**: an SDL 2 window with ImGui's demo and a panel of its own (a colour
  and a slider that change the background), drawn by OpenGL 3, on sdl2 0.2.1, imgui 0.1.0,
  imgui-sdl2 0.1.0 and imgui-opengl3 0.1.0, pinned by its `dazzle.lock`; with its README,
  screenshot and a row in `examples/README.md`. It builds in `every_example_builds` and is
  held to `dz fmt`. Run on Linux on the real display: 60 fps, a slider drags, a header
  opens, and Escape quits with every backend dropped in order. `--frames N` quits after N
  frames, for CI.

## Where the code is

| What | Where |
|---|---|
| the bindings | `../imgui-sdl2`, `../imgui-opengl3` (`dazzle-lang/…`) |
| what they sit on | T-0740 (`../sdl2`), T-0741 (`../imgui`) |
| the example | `examples/imgui` |
| the same backends on SDL3, through `import cpp` | `examples/sdl3/src/ui.dz`, `examples/sdl3/dazzle.toml` |
