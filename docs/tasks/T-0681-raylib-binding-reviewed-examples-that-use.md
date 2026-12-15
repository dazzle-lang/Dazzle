---
id: T-0681
title: raylib's binding reviewed, and the examples that use raylib moved onto it
milestone: M7b
status: open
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

The names: `dz bind` writes `DrawText` as `draw_text`, Dazzle's spelling of a function
(§7). That was the generator's choice, not a decision of the user's: say so before the
examples move, since every call in them changes spelling.

Done means: the binding is in the repository with no `#[review]` left that an example
calls, the three examples build and run through it, and `dz check` on the binding lists only
what nobody has reviewed yet.

## Where the code is

| What | Where |
|---|---|
| the generator | `crates/dz/src/bind.rs` |
| raylib's recipe | `examples/raylib/dazzle.toml` |
| the examples that call raylib | `examples/raylib`, `examples/breakout`, the roguelike (T-0138) |
| the test that builds every example | `every_example_builds`, `crates/dz/tests/` |
| the pattern a reviewed function follows | spec §15.2, "A binding for a library with handles" |
