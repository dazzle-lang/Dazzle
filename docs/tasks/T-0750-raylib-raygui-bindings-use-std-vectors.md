---
id: T-0750
title: raylib's and raygui's bindings use std's vectors, matrix and quaternion (r297)
milestone: M7b
status: done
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

## Done (2026-12-20)

raylib's binding 0.5.0 and raygui's 0.4.0 name no vector, matrix or quaternion of their own:
`Vec2`, `Vec3`, `Vec4`, `Mat4` and `Quat` are std's. It was first built over raylib's 0.3.3,
a checkout that had not fetched: raylib 0.4.0 (2026-12-17) had split the binding into `core`
and `gl` and made the window and the frame values, so the work was ported onto it and
released as 0.5.0, and raygui and the programs here moved through 0.4.0's API with it.

- **What std computes the same is std's.** Of raymath's 146 functions, `core/src/math.dz`
  (still generated, by `tools/gen_math.py`) binds 33, and leaves 113 to std. Each of those
  is computed both ways in `core/src/std_agrees_test.dz`: by raymath through `rmath::` and
  by std, under the name the generator's table gives it, and the two are held alike. That
  test is what makes leaving one to std safe, and a row that fails sends it back into the
  table.
- **What std has not is a trait per type, not a free function** (the user's suggestion,
  2026-12-20): `Vector2Math` to `QuaternionMath`, implemented in `rl` for std's types, so
  `v.line_angle(end)` and `Mat4::frustum(…)` read as std's own methods do and need no
  import. Among them: `add_value`, `float_equals` (raymath's tolerance grows with the
  numbers), `clamp_length_between`, `Vec2::transformed(m)`, `perpendicular`, `barycenter`,
  `unprojected`, `cubic_hermite`, `Vec3::ortho_normalize`, `Mat4::rotation_xyz` and
  `rotation_zyx`, `frustum`, `trace`, and on `Quat` `nlerp`, `lerp_components` (raymath's
  lerp is not normalized), `divide`, `cubic_hermite_spline`, `from_euler_xyz` and
  `to_euler_xyz` (raymath turns around x, then y, then z; std's `from_euler` around z,
  then x, then y). None went into std: each is one framework's.
- **Two found in raymath.** `MatrixDecompose` takes the scale from the rows, `m0, m4, m8`,
  so it undoes `MatrixCompose` only when the scale is even on every axis; its old test used
  `(2, 2, 2)`. std's `decompose` undoes `compose` for any scale, so leaving it to std fixed
  it for Dazzle programs. And `MatrixRotateXYZ` is std's `rotation_x * rotation_y *
  rotation_z` (z applied first), `MatrixRotateZYX` the other order, which the test pins.
- **A matrix is copied at the call; the vectors are not.** `Mat4` holds a column at a time
  and raylib's `Matrix` a row, so `matrix_to_c` copies the 16 floats by name, and an array
  of them (`draw_instanced`, `rl::gl::set_uniform_matrices`) goes through `matrices_to_c`,
  a `List` of raylib's. Measured before it was chosen (the user asked, 2026-12-20): 3.7 ns a
  matrix with gcc and 7.0 with clang, inlining kept off, beside 1.8 and 2.6 for the plain
  copy the binding made before, so about 2 to 4 ns more a matrix; raylib's own
  `DrawMeshInstanced` converts each matrix again before it uploads it. `rlMultMatrixf`'s
  16 floats are `m0` to `m15`, a column at a time, so `rl::gl::mult_matrixf` reads them out
  of `cols`. The vectors go to raylib as they are, which `core/src/layout_test.dz` holds by
  `sizeof`, `alignof` and values read back both ways, and the matrices' copy against
  raymath's `MatrixTranslate`.
- **raygui over a binding of two modules was refused (T-0754).** raylib 0.4.0's `gl` imports
  raylib's header as `core` does, and raygui's header includes it, so each declared `Color`;
  `dz` took raygui's declaration as the one the others share and blamed raylib's types on
  raygui's private import (DZ0311). Fixed in `dz_resolve` with T-0754, which raygui 0.4.0
  needs.
- **A raylib model owns its texture.** `dazzle-lang/cgltf`'s `raylib_model.dz` kept each
  image's texture once and freed them all at the end; 0.4.0's `Model` takes the texture it
  is painted with and frees it, and shares none, so the file now keeps each image's pixels,
  decoded once, and makes a texture of them for each model painted with it. Models that
  share an image each hold a copy on the GPU.
- raylib's 80 tests pass with gcc and clang here, and its CI's five rows on the v0.5.0 tag;
  raygui's 108 pass with gcc and clang; `dz bind native --out .` run again over `core` adds
  what it added to 0.4.0, nothing new. `breakout`, `raylib`, `roguelike` and cgltf's
  `raylib_model`, `viewer` and `shapekeys` build warning-free and draw as before, the
  textured glTF level painted. `breakout` hands its `Vec2` ball to raylib as it is; cgltf's
  examples lost every copy from `List<Vec3>` into raylib's, `shapekeys` its buffers for them.
- Spec §7's orphan-rule examples named `rl::Vector2` and `rl::Matrix`, which are gone; they
  name Box2D's `b2::b2Vec2`, a header's type that stays its own, and §15.2 names 0.5.0.
- Not measured on Windows.

## Where the code is

| What | Where |
|---|---|
| how sdl2 did it | `dazzle-lang/sdl2` `src/geometry.dz` (`points_ptr`, `fpoints_ptr`), `src/binding_test.dz` `layouts_are_sdl_s` |
| `std`'s types | `crates/dz_project/src/std/math/` |
| the conversions, `matrix_to_c`, `matrices_to_c` | `dazzle-lang/raylib` `core/src/raylib.dz`, top |
| raymath's traits, and the table of where each function went | `dazzle-lang/raylib` `core/src/math.dz`, `tools/gen_math.py` (`T`) |
| each function left to std, computed both ways | `dazzle-lang/raylib` `core/src/std_agrees_test.dz` |
| the layouts | `dazzle-lang/raylib` `core/src/layout_test.dz` |
| a model's texture from glTF | `dazzle-lang/cgltf` `examples/raylib_model/src/raylib_model.dz` (`GltfTextures`), copied into `viewer` and `shapekeys` |
| why raygui's header types were blamed on raygui | T-0754, `crates/dz_resolve/src/lib.rs` `unify_foreign_types` |
| the rule | spec §15.2, "What the types show is safe is a plain call"; D-0173 point 6 |
