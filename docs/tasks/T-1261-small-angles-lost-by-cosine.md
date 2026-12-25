---
id: T-1261
title: A small angle is lost where it is read from its cosine
milestone: M12
status: done
kind: bug
area: stdlib
filed: 2026-12-25
---

Found by `tools/fuzz_std.py` (T-1260). The cosine of an angle under a third of a thousandth of a radian is 1 to the last bit of an
`f32`, and three functions of `std/math` read the angle from it:

- `Quat::from_rotation_arc(a, b)` gave no rotation at all for two directions within 1.4 thousandths of a radian, and half a
  turn for two as nearly opposite: off by as much, a metre and a half at a kilometre;
- `a.angle_to(b)` gave 0, or a noise of up to a thousandth, for two rotations that near, and `q.angle_to(q)` was 0.00069 for some
  `q`. So `rotate_towards` jumped to its end, or never reached it;
- `Vec3::slerp` went straight between two directions within 0.03 of a radian, so what it gave was up to an eighth of a thousandth
  shorter than either.

**Done** (2026-12-25). Each reads the angle where nothing is lost: the arc from the two directions' sum, `angle_to` from the lengths of
the rotations' difference and sum, `slerp` from the sine. Forty angles from a tenth of a radian to a millionth are right to within
a millionth, and 300 random cases of each to within five.

`Quat::slerp` was right already, and so were `Mat4`'s functions, `look_at`, the projections and the inverses.

Test: `small_angles` in `tests/run/math`.

## Where the code is

| What | Where |
|---|---|
| the arc and the angle between rotations | `from_rotation_arc`, `angle_to` in `crates/dz_project/src/std/math/quat.dz` |
| a direction part of the way to another | `slerp` in `crates/dz_project/src/std/math/vec3.dz` |
