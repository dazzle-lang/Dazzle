---
id: T-0750
title: raylib's and raygui's bindings use std's vectors, matrix and quaternion (r297)
milestone: M7b
status: open
kind: feature
area: interop
---

Spec r297 (D-0173 point 6, revised, the user's call, 2026-12-20): a binding's vectors are
`std`'s. SDL 2's binding (0.2.0) and ImGui's do so; `dazzle-lang/cgltf` already used `Vec3`.
raylib's binding still has its own `Vector2`, `Vector3`, `Vector4`, `Matrix` and
`Quaternion`, with `to_vec2()` and `from_vec2()` to reach `std`'s, and raygui's binding,
which builds on raylib's, takes raylib's `Vector2`. A program over raylib and ImGui has two
vector types and converts between them by hand.

What to do, in `dazzle-lang/raylib` and then `dazzle-lang/raygui`, each a new minor version,
since a program naming `rl::Vector2` breaks:

- `Vector2`, `Vector3`, `Vector4` become `Vec2`, `Vec3`, `Vec4`, converted at each call, and
  a slice of them is handed to raylib as it is: the layouts agree, which a test holds by
  `sizeof`, `alignof` and a value read back through the pointer, as sdl2's
  `layouts_are_sdl_s` does.
- `Quaternion` becomes `Quat`, if `std`'s is laid out as raylib's `x, y, z, w`; otherwise it
  is converted at each call.
- `Matrix` becomes `Mat4`, converted at each call. The layouts do **not** agree: raylib's
  fields are `m0, m4, m8, m12, m1, …`, so its memory holds the first row first, while
  `Mat4` is `cols: [4]Vec4`, the first column first. The conversion is a transpose, and a
  test pins it against raymath's `MatrixTranslate` or similar, whose result is known.
- raymath's functions in `math.dz` that `std` already has (`dot`, `length`, `normalized`,
  `distance`, `lerp`, …) go; those it has not stay as free functions over `std`'s types, or
  move into `std` if they are general enough (the user's call for each that would).
- `tests/run`'s and `examples/`' raylib programs here, `breakout`, `roguelike`, `raylib`,
  move with it, and their `dazzle.lock` pins the new version.

Done when both bindings name no vector type of their own, check with nothing awaiting review,
pass their tests on all four CI rows, are tagged, and the examples here build on them.

## Where the code is

| What | Where |
|---|---|
| raylib's vector types | `dazzle-lang/raylib` `src/raylib.dz` (`Vector2` to `Matrix`), `src/math.dz` (`Quaternion`, raymath) |
| the bridge to `std`'s | `dazzle-lang/raylib` `src/vector.dz` (`to_vec2`, `from_vec2`) |
| how sdl2 did it | `dazzle-lang/sdl2` `src/geometry.dz` (`points_ptr`, `fpoints_ptr`), `src/binding_test.dz` `layouts_are_sdl_s` |
| `std`'s types | `crates/dz_project/src/std/math/` |
| the rule | spec §15.2, "What the types show is safe is a plain call"; D-0173 point 6 |
