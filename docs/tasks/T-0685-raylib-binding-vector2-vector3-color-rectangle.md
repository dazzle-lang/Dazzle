---
id: T-0685
title: "raylib's binding: Vector2, Vector3, Color and Rectangle get their methods"
milestone: M7b
status: done
kind: feature
area: interop
---

Split from T-0681. D-0173 point 6 is why a binding's types are its own rather than the
header's: they can carry what Dazzle code wants of them. `bindings/raylib` copies `Vector2`,
`Vector3`, `Color` and `Rectangle` by value (`vector2_to_c`, `vector2_from_c`) and gives
them nothing yet.

- `Vector2` and `Vector3`: the operators (`Add`, `Sub`, `Neg`, `Mul<f32>`, `Div<f32>`),
  `dot`, `length`, `length_squared`, `normalize`, `distance`, `lerp`; `Vector2::ZERO`.
  raylib's own `raymath.h` names what a raylib user expects.
- `Color`: `fade(alpha)`, and the colour constants are already there.
- `Rectangle`: `contains(point)`, `overlaps(other)`, `center()`.

Written by hand in their own files of the binding (`src/vector2.dz` and so on), not by
`dz bind`, so regenerating (T-0682) leaves them alone. A test in the binding, `dz test
bindings/raylib`, or a run program, shows each; breakout's `to_rl` and its own vector sums
can then use them.

Done means: the four types have these methods, tested, and breakout uses what it can.

## Done (2026-12-15)

`bindings/raylib/src/vector.dz`, by hand: `Vector2` and `Vector3` with `+`, `-`, unary `-`,
`* f32`, `/ f32` and `==`, `zero`, `dot`, `length`, `length_squared`, `normalized`,
`distance`, `lerp`, `Vector2::rotated` and `Vector3::cross`, named as `std`'s `Vec2` and
`Vec3` name them (`normalized`, not raymath's `normalize`), and `to_vec2` / `from_vec2`
(`to_vec3`, `from_vec3`) to reach `std`'s for the rest; `Color::fade` and `==`;
`Rectangle::contains`, `overlaps` and `center`. `vector_test.dz` tests them with `dz test
bindings/raylib`, which `every_binding_checks_and_passes_its_tests` runs, with `dz check`
holding every binding to its review warnings alone. Breakout draws its ball, a `std` `Vec2`,
through `rl::Vector2::from_vec2`; its rectangles are its own `Rect`, from rules that use only
`std`, so `to_rl` stays.

## Where the code is

| What | Where |
|---|---|
| the types | `bindings/raylib/src/raylib.dz`, the top; their methods `src/vector.dz` |
| a type of the binding's with methods | `bindings/raylib/src/image.dz` |
| operator traits | spec §9, `crates/dz_project/src/std/core/` |
