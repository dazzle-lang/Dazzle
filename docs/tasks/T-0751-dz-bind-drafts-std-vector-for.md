---
id: T-0751
title: dz bind drafts std's vector for a library struct that is only a vector
milestone: M7b
status: open
kind: feature
area: interop
---

Spec r297 (D-0173 point 6, revised): a library's struct that is only a vector, two to four
numbers of one type, is `std`'s `Vec2`, `Vec2i`, `Vec3`, `Vec3i` or `Vec4` in its binding.
`dz bind`'s draft still copies such a struct under the library's name, `Vector2` or
`SDL_FPoint`, and the person reviewing it replaces it by hand, as sdl2's 0.2.0 did.

The draft should write `std`'s type itself: where a struct's fields are two to four of one
of `f32` or `i32`, named `x, y`, `x, y, z` or `x, y, z, w`, the draft uses the matching
`std` type for every parameter, result, field and slice of it, with the conversion at each
call and a slice handed to C as it is (the layouts agree when the field names and types
do). The conversion functions it writes for the binding's own types are written for these
too. A struct whose fields are named otherwise (`r, g, b, a`, `w, h`) stays the binding's
own. A rerun of `dz bind` over a binding that did this must add nothing.

Done when `dz bind` on a header with `typedef struct { float x, y; } V2;` drafts `Vec2`
for it, a test pins it, and a rerun over sdl2's 0.2.0 binding adds nothing for its points.

## Where the code is

| What | Where |
|---|---|
| the draft's structs | `crates/dz/src/bind.rs` |
| what the review did by hand | `dazzle-lang/sdl2` `src/geometry.dz`, 0.2.0 |
| the tests of `dz bind` | `crates/dz/tests/run.rs` `a_binding_follows_its_header` and the tests near it |
