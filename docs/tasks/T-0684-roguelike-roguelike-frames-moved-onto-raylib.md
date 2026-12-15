---
id: T-0684
title: The roguelike and roguelike_frames moved onto raylib's binding
milestone: M7b
status: done
kind: feature
area: interop
---

Split from T-0681, which moved `examples/raylib` and `examples/breakout` onto
raylib's binding (2026-12-15), now
`dazzle-lang/raylib`, its own repository, and left these two for after T-0138's branch, which a
subagent was finishing at the time, lands: both change the same files.

What to do, as T-0681 did for breakout:

1. In each manifest, `rl = { git = "https://github.com/dazzle-lang/raylib", version =
   "0.1.0" }` in place of `rl = { cpp = "raylib" }`, and the `[cpp.libs.raylib]` sections
   gone; the example keeps its `dazzle.lock`, which `dz build` extends with the binding's
   commit.
2. Each call respelt: `rl::DrawText` is `rl::draw_text`. The script T-0681 used maps every
   `rl::CamelCase` call to the binding's name and says which have none; types (`rl::Color`,
   `rl::Rectangle`, `rl::Vector2`) and constants (`rl::KEY_LEFT`, `rl::RAYWHITE`) keep their
   names. A name it cannot map is a function under `#[review]` or a type the binding owns
   now (`Image`, `Font`, `Sound`, `Music`, `Wave`, `Shader`, which are methods): review it in
   the binding, or call the method.
3. `dz build` on each, clang and gcc warning-clean, and `dz build --target web` on the
   roguelike, which `every_web_example_builds_for_the_web` builds (it follows a git
   dependency, through the lock, to the binding's `.target.web]` recipe). Run it on a display and
   look at it.
4. The roguelike's README, and any page of the site that quotes its raylib calls.

Done means: no example has a `[cpp.libs.raylib]` of its own, and both build and run through
the binding.

## Done (2026-12-15)

The roguelike's window depends on `dazzle-lang/raylib` 0.1.0 by git, its recipe gone from
its manifest, and its 96 raylib calls are respelt by the script (every one has a binding
function that needs no review). It builds, and for the web, and was run on a display: the
title screen, a new game, the hero moving by the arrows. `roguelike_frames` calls no
raylib, only the game, so it had nothing to move.

## Where the code is

| What | Where |
|---|---|
| the binding | `bindings/raylib` |
| the examples | `examples/roguelike`, `examples/roguelike_frames` |
| how breakout was moved | T-0681, `examples/breakout/dazzle.toml` |
| the web test | `every_web_example_builds_for_the_web`, `crates/dz/tests/run.rs` |
