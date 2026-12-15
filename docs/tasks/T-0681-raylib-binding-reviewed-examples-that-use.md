---
id: T-0681
title: raylib's binding reviewed, and the examples that use raylib moved onto it
milestone: M7b
status: done
kind: feature
area: interop
---

Part 6 of T-0679 (D-0173): `dz bind rl --path examples/raylib` writes raylib's binding
(598 functions: 287 plain calls, 311 under `#[review]`, 16 structs of its own), which checks
with one warning per function awaiting review and nothing else. `examples/raylib`'s program,
moved onto it in a scratch copy, built warning-clean on clang and gcc and ran the same
(2026-12-15). What is left is the review and the move, in the repository.

1. **Where the binding lives.** A module in the repository that the examples depend on by
   path, `bindings/raylib` or `examples/bindings/raylib`: `every_example_builds` builds the
   examples, and each example's `dazzle.lock` pins raylib's commit today, so the lock has to
   follow the recipe into the binding (or the examples' locks keep pinning it). Settle this
   first, since breakout and the roguelike both depend on it.
2. **The review**, by the groups the draft writes, the largest first: `Image` (81),
   pointers to numbers (52), `Mesh`, `AudioStream`, `Music`, `Font`, `Sound`, text, `Model`,
   `Shader`, `Wave`, and the rest. Each type that holds a pointer becomes a struct of the
   binding that owns it and frees it in `drop` (spec §15.2, "A binding for a library with
   handles"): `Image` freed by `UnloadImage`, `Font` by `UnloadFont`, and so on. A pointer to
   many becomes a slice; one written back becomes `&mut`. What the review cannot make safe
   stays out, or stays marked.
   The recipe's `spans` (spec §15.1) already turns a pointer and its length into a slice,
   and a slice of numbers is safe, but the generator's type rule (`Gen::pass`) sets every
   slice apart today as "not plain data": teach it a slice of plain elements first, with a
   case in `a_binding_is_generated_from_a_header`, and a `spans` entry then reviews a
   function by the recipe, with no hand-written body.
3. **The binding's own types** (D-0173 point 6): `Vector2` and `Vector3` with operators
   (`Add`, `Sub`, `Mul<f32>`), `dot`, `length`, `normalize`; `Color` with the constants;
   `Rectangle` with `contains`. Not required for the move, but the reason the types are the
   binding's.
4. **The move**: `examples/raylib`, then breakout and the roguelike (T-0138), which call
   raylib directly today, through the binding only, with `rl = { cpp = "raylib" }` and
   `[cpp.libs.raylib]` gone from their manifests. `every_example_builds` must still pass,
   on every system CI runs.

The names: `dz bind` writes `DrawText` as `draw_text`, Dazzle's spelling of a function,
which the user settled on 2026-12-15 (D-0173), so every raylib call in the examples changes
spelling with the move.

Done means: the binding is in the repository with no `#[review]` left that an example
calls, `examples/raylib` and breakout build and run through it, and `dz check` on the binding
lists only what nobody has reviewed yet. Moving the roguelike is T-0684, after T-0138's
branch lands; point 3 is T-0685.

## Done (2026-12-15)

- **Where it lives: `bindings/raylib`**, module `raylib`, written by `dz bind rl --path
  examples/roguelike` (breakout already depended on it), with the recipe for every system
  and the web, and a README. Each example keeps its own `dazzle.lock`, which pins raylib's
  commit for the binding's recipe, since a lock is the root's (spec §3.2).
- **The move.** `examples/raylib` and `examples/breakout` depend on it by path, with no
  recipe of their own, and each `rl::CamelCase` call is respelt (`rl::draw_text`). Both
  build warning-clean on clang and gcc and ran on a display: the raylib window, and
  breakout's paddle moving on the arrow key. Breakout builds for the web through it.
  `every_web_example_builds_for_the_web` follows a path dependency to find a
  `.target.web]` recipe, since breakout's is in the binding now, and CI holds `bindings/` to
  `dz fmt` as it does `examples/`.
- **Reviewed: the handle types.** `Image`, `Font`, `Sound`, `Music`, `Wave` and `Shader` are
  structs of the binding that own the library's value and free it in `drop`, each in its own
  file, with 127 of the draft's functions as their methods (`Image::load`,
  `image.flip_horizontal()`, `font.draw_text_ex(…)`); 184 stay under review, from 311. A
  draft moved only where every question it asks is about those types; the rest, a pointer
  to an unknown number of values first, stay. What reading raylib found:
  - A font and a shader are freed through the window's GL context, and a sound and a music
    stream through the audio device's lock, which `close_window` and `close_audio_device`
    end. A program calls those last in `main`, before its values go out of scope, so each
    `drop` checks `IsWindowReady` or `IsAudioDeviceReady` first and leaves the value to
    the process's end otherwise. A scratch program (an image drawn into, copied to a
    texture, a font loaded and the default one) ran, and its log shows the font left after
    `close_window`.
  - `LoadSoundAlias` shares its source's samples and is freed by `UnloadSoundAlias`, so an
    alias that outlives its source reads freed memory: left under review.
  - `UnloadFont` and `UnloadShader` skip the default font and shader, so
    `Font::default()` is safe to drop.
- **`long` found by the web build.** `GetFileModTime` returns a C `long`, 64 bits on
  Linux and 32 on the web and Windows, so a binding written on Linux said `i64` and did not
  check for the web. The importer now records that a `long` is the target's width
  (`CInt::varies`, the header cache's format 23; `int64_t`, a `long` on Linux, is not), and
  `dz bind` returns one as `i64` with a cast, which holds every target's, and sets a `long`
  parameter or field apart for review.
- **The guide** (`docs/agents/write-a-program.md`) still imports the header, since a
  program outside this repository cannot reach `bindings/raylib`, and its recipe is the
  binding's now; its test maps the example's calls back to the header's names to compare.

## Where the code is

| What | Where |
|---|---|
| the generator | `crates/dz/src/bind.rs` |
| the binding, and raylib's recipe | `bindings/raylib` |
| its reviewed types | `bindings/raylib/src/{image,font,sound,music,wave,shader}.dz` |
| the examples that call raylib | `examples/raylib`, `examples/breakout`; the roguelike is T-0684 |
| a C `long` | `CInt::varies`, `crates/dz_cppimport/src/lib.rs`; `varies` in `bind.rs` |
| the test that builds every example | `every_example_builds`, `crates/dz/tests/` |
| the pattern a reviewed function follows | spec §15.2, "A binding for a library with handles" |
