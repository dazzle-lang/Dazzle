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

## Where it stands (2026-12-20)

- **`dazzle-lang/imgui-opengl3`** is published (`Renderer`, a test that builds and links
  the backend, README, CI), on `imgui` 0.1.0 by git. **Not tagged yet**: tag `v0.1.0` once
  its first CI run (50570603251) is green on all four rows.
- **imgui-sdl2** is written at `~/Documents/rustprojects/imgui-sdl2`, **not committed nor
  published**: `Platform` (`for_opengl`, `for_other`, `new_frame`, `process_event`,
  `poll_event`, gamepad and mouse-capture modes), a test on SDL's dummy driver, README, CI
  (which also runs `examples/opengl3` five frames under Xvfb on Linux), and that example.
  Its manifests still name `path` dependencies. Once sdl2 `v0.2.0` and imgui-opengl3 `v0.1.0`
  are tagged: in `dazzle.toml`, `imgui = { git = "https://github.com/dazzle-lang/imgui",
  version = "0.1.0", pub = true }` and `sdl = { git = "https://github.com/dazzle-lang/sdl2",
  version = "0.2.0", pub = true }`; in `examples/opengl3/dazzle.toml`, `sdl`, `imgui` and
  `imgui_opengl3` by git (0.2.0, 0.1.0, 0.1.0) and `imgui_sdl2 = { path = "../.." }`; `rm -rf
  build examples/opengl3/build`, `dz test .` and `dz build examples/opengl3` (which write the
  `dazzle.lock` files, committed as sdl2's are), then `git add -A && git commit`, `gh repo
  create dazzle-lang/imgui-sdl2 --public --description "Dear ImGui's SDL 2 platform for
  Dazzle" --homepage https://dazzle-lang.github.io --source . --push`, and tag `v0.1.0` once
  its CI is green.
- Both ran together on the real display (see below).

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

## Where the code is

| What | Where |
|---|---|
| the bindings | `../imgui-sdl2`, `../imgui-opengl3` (`dazzle-lang/…`) |
| what they sit on | T-0740 (`../sdl2`), T-0741 (`../imgui`) |
| the same backends on SDL3 today | `examples/sdl3/src/ui.dz`, `examples/sdl3/dazzle.toml` |
