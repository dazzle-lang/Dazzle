---
id: T-0753
title: std's math, compared with glam, Godot and Unity, and what it lacks
milestone: M7b
status: done
kind: feature
area: stdlib
---

The user asked, while T-0750 moved raylib's binding onto `std`'s types, to revise `std`'s
math by what other frameworks have and use a lot, not by what one library has: `std` is not
changed for a library's sake. raylib's `Vector2Angle` is `angle_to`, the name glam and
Godot give it. The user agreed (2026-12-20) to keep `std`'s own math and grow it from the
tables below.

## Done (2026-12-20), r299

Taken: every row at least two of glam, Godot and Unity have, named as glam names them,
since `std` already follows glam (`perp`, `extend`, `xy`): `move_towards` (glam, Unity)
over Godot's `move_toward`, `clamp_length(max)` as Unity's `ClampMagnitude` takes it. What
the spec's §14.4 now lists, and r299 says, is what was added. `Quat::to_euler` and
`to_axis_angle` and `Mat4::decompose` return tuples. `Mat4::compose` takes translation,
rotation and scale in that order, as Unity's `TRS` and raymath's `MatrixCompose` do.

Two compiler gaps the operators needed, both bugs of their own:

- **A number on the left of a struct never reached an `impl`.** `impl Mul<Vec2> for f32`
  was accepted (D-0087 names it), but `2.0 * v` was refused (`DZ0514`) and, once the
  checker took it, `dz_c` lowered a number's `mul` as C's `*` whatever its operand. Now the
  checker goes through the number's implementation, an untyped `2` taking the type of the
  one number that has one (`number_on_left`), and `dz_c` lowers the machine's operator only
  where both operands are numbers.
- **`v *= 2` with two `MulAssign` implementations emitted C that does not compile**: the
  operand was checked with no context, stayed an `i32`, and went to whichever
  implementation came first, `MulAssign<Vec2>`. It is now checked as `v * 2`'s is, once to
  pick the implementation and then against its `Rhs`.

Left out, each for a reason:

- **Indexing `v[i]`**, which all three have: `Index` returns a reference into one of the
  fields, which `in self@…` cannot name for a struct of plain fields without a view of its
  own. Rarely needed beside `.x`; its own task if a program wants it.
- **`Mat4::IDENTITY`** beside `Mat4::identity()`, which would be two spellings of one thing.
  `Quat::IDENTITY` is added, `Quat` having no `identity()`.
- **`%` on vectors** (glam's `Rem`), `splat`, `with_x`, `element_sum`, `min_element`,
  `direction_to`, `snapped`, `smooth_damp`, `sin_cos`, `any_orthogonal`,
  `look_rotation`, `from_rotation_x` on `Quat`: one framework each, or another call away.
- **New types**, `Mat3`, a 2D transform, a rectangle: each is a decision of its own.

Pinned by `tests/run/math` (`src/grown.dz`), each against a value worked out by hand or
the operation that undoes it, warning-clean under gcc and clang, debug and release;
`typed`'s `scalar_on_the_left`; and `tests/errors/number_times_a_struct_without_its_impl.dz`.

## Why `std` has its own math, and not a C library's

The user asked whether Dazzle needs its own math at all, since C libraries each have one.

- **One type across libraries** (D-0173 point 6, r297). raylib, SDL, Box2D, ImGui and
  sokol each declare their own `Vector2`; a program on two of them would convert between
  them by hand. `dz bind` drafts `std`'s, so they agree, converting at the boundary.
- **The C libraries disagree** on what a matrix is: DirectXMath is row-major on row
  vectors, raylib's `Matrix` names its fields column-major and lays them out row by row,
  GLM is column-major and C++ templates, Metal's `simd` is Apple's. A fixed convention in
  `std` (column-major, column vectors, D-0055) converted at each binding is simpler than a
  program choosing one library's.
- **Operators and methods**: a C library is free functions (`Vector2Add(a, b)`); Dazzle
  code wants `a + b`, and no module but `std` can give `std`'s types operators (D-0031).
- **Dazzle code written for no C library** (a physics or path-finding module, a tool, an
  embedded program) still needs a vector, and should not depend on raylib for it.
- **Speed is not the reason, either way.** An optimised build links Dazzle's C with LTO
  (T-0154: ThinLTO with clang, GCC's own, `/GL` with msvc), so a call to `Vec2::normalized`
  in `std.c` is inlined as raymath's `static inline` is. A debug build, TCC and a web build
  do not inline across files. The conversions at a binding are field copies the optimiser
  removes where it inlines them.
- **What stays a library's**: SIMD-wide types, large or dynamic matrices and linear algebra
  (Eigen, Blaze), geometry kernels. `std`'s math is the small fixed-size kind games and
  tools use everywhere.

## What `std` had (r298)

`Vec2`, `Vec3`, `Vec4` (`f32`), `Vec2i`, `Vec3i`, `Quat`, `Mat4`, `DepthRange`; `Float`
and `Integer` on the scalars; `PI`, `TAU`, `E`. No `Mat3`, `Mat2`, rectangle, `Vec4i`.

## What glam 0.34, Godot 4 and Unity 6 have that `std` does not

Read 2026-12-20 from glam's docs.rs pages, Godot's class reference and Unity's script
reference. A row marks one that two or three of them have; one only one has is left out.

**Operators**, the gap that most changes how code reads:

| Missing | glam | Godot | Unity |
|---|---|---|---|
| `Vec / Vec`, component-wise (`Vec2`, `Vec3`, `Vec4`) | yes | yes | (Scale) |
| `Vec4 * Vec4` | yes | yes | yes |
| `f32 * Vec` (scalar on the left) | yes | yes | yes |
| `Vec % Vec`, `Vec % f32` | yes | (posmod) | |
| `+=`, `-=`, `*=`, `/=` on each: none of `std`'s math implements `AddAssign` and the rest, and `+=` does not fall back to `+` (§11.2), so `v += w` is refused today | yes | yes | yes |
| `Quat * f32`, `Quat + Quat`, `Quat - Quat`, `-Quat` | yes | yes | |
| `Mat4 + Mat4`, `Mat4 - Mat4`, `Mat4 * f32`, `-Mat4` | yes | | |
| `Vec2i`, `Vec3i`: `*` and `/` by a vector, `/` and `%` by `i32` | yes | yes | |
| indexing `v[i]` | yes | yes | yes |

**Vectors** (`Vec2`, `Vec3`, `Vec4` unless said):

| Missing | glam | Godot | Unity |
|---|---|---|---|
| constants `ZERO`, `ONE`, `X`, `Y`, `Z`, `NEG_X`… (Godot, Unity: `UP`, `RIGHT`…) | yes | yes | yes |
| `splat(f)` | yes | | |
| `distance_squared` | yes | yes | |
| `angle_to(v)` | yes | yes | (Angle) |
| `Vec2::from_angle(a)` | yes | yes | |
| `clamp(lo, hi)` per component | yes | yes | |
| `clamp_length(max)` / `limit_length` | yes | yes | (ClampMagnitude) |
| `move_towards(to, step)` | yes | yes | yes |
| `project_onto(v)`, `reject_from(v)` | yes | yes | yes |
| `reflect` on `Vec2` (`Vec3` has it), `refract` | yes | yes | yes |
| `slerp` on `Vec3` | yes | yes | yes |
| `floor`, `ceil`, `round`, `fract`, `sign`, `recip` | yes | yes | |
| `is_finite`, `is_nan`, `is_normalized` | yes | yes | |
| `approx_eq(v, epsilon)` | yes | yes | (==) |
| `min_element`, `max_element`, `element_sum` | yes | (axis index) | |
| `direction_to(v)` | | yes | |
| `perp_dot` / 2D `cross` | yes | yes | |
| `distance` on `Vec4`; `min`, `max`, `abs` on `Vec4` | yes | yes | |
| `with_x(f)`… | yes | | |
| `Vec3`: `signed_angle_to(v, axis)`, `rotated(axis, angle)`, `any_orthogonal` | yes | yes | yes |
| `Vec2i`/`Vec3i`: `min`, `max`, `clamp`, `abs`, `chebyshev`, `length_squared` | yes | yes | |
| conversions `Vec2i` from `Vec2` (floor, round) | yes | yes | (FloorToInt) |

**Quaternions**:

| Missing | glam | Godot | Unity |
|---|---|---|---|
| `IDENTITY` | yes | yes | yes |
| `inverse` (it has `conjugate`) | yes | yes | yes |
| `lerp` / `nlerp` | yes | | yes |
| `from_rotation_x`, `_y`, `_z` | yes | | |
| `from_rotation_arc(a, b)` (between two vectors) | yes | | (FromToRotation) |
| `from_mat4` / `from_mat3` | yes | | |
| `to_axis_angle`, `to_euler` | yes | yes | yes |
| `angle_to(q)` | yes | yes | (Angle) |
| `rotate_towards(q, step)` | yes | | yes |
| `look_rotation(forward, up)` | | (Basis.looking_at) | yes |
| `length_squared`, `is_normalized` | yes | yes | |

**Matrices**:

| Missing | glam | Godot | Unity |
|---|---|---|---|
| `Mat4::IDENTITY`, `ZERO` | yes | yes | yes |
| `from_rotation_x`, `_y`, `_z`, `from_quat`, `from_euler` | yes | (Basis) | (Rotate) |
| `from_scale_rotation_translation`, `to_scale_rotation_translation` (compose, decompose) | yes | | (TRS) |
| `col(i)` (it has `row`), `from_cols`, `from_rows` | yes | | yes |
| `project_point` (divides by w) | yes | | yes |
| `try_inverse` is `inverse`, already `?` | yes | | |
| `Mat3` (normals, 2D transforms) | yes | (Basis) | |
| a 2D affine / `Transform2D` | yes | yes | |

**Scalars** (`Float`):

| Missing | glam | Godot | Unity |
|---|---|---|---|
| `inverse_lerp(a, b)`, `remap` | | yes | yes |
| `smoothstep` | yes | yes | yes |
| `move_towards(to, step)` | | yes | yes |
| `wrap(lo, hi)`, `rem_euclid` / `posmod` | yes | yes | (Repeat) |
| `ping_pong` | | yes | yes |
| `lerp_angle`, `angle_difference` | | yes | yes |
| `approx_eq` | yes | yes | yes |
| `snapped(step)` | | yes | |
| `sin_cos` | yes | | |
| `sinh`, `cosh`, `tanh` | yes | yes | |
| `smooth_damp` (a spring toward a target) | | | yes |

## Where the code is

| What | Where |
|---|---|
| `std`'s math | `crates/dz_project/src/std/math/*.dz`, listed in `STD_SOURCES` |
| `Float`'s methods, in C | `crates/dz_c/src/num.rs`, `num_call` |
| a number on the left | `crates/dz_check/src/check.rs`, `number_on_left`; `crates/dz_c/src/lower.rs`, the `numbers` test before `operator_method` |
| a compound assignment's operand | `crates/dz_check/src/check.rs`, `assign_through_trait` |
| the tests | `tests/run/math/src/grown.dz`; `tests/workspace/typed/src/typed.dz` `scalar_on_the_left` |
| the decision it rests on | `docs/decisions/D-0055-standard-library-s-math.md` |
| why a call into `std` is inlined | `crates/dz/src/cbuild.rs`, the `lto` flag (T-0154) |
| what raylib's binding holds that `std` lacks | `dazzle-lang/raylib` `src/math.dz`, `src/vector.dz` |
