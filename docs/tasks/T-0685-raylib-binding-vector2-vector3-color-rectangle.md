---
id: T-0685
title: "raylib's binding: Vector2, Vector3, Color and Rectangle get their methods"
milestone: M7b
status: open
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

## Where the code is

| What | Where |
|---|---|
| the types | `bindings/raylib/src/raylib.dz`, the top |
| a type of the binding's with methods | `bindings/raylib/src/image.dz` |
| operator traits | spec §9, `crates/dz_project/src/std/core/` |
