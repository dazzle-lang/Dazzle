---
id: T-0751
title: dz bind drafts std's vector for a library struct that is only a vector
milestone: M7b
status: done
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

## Done (2026-12-20)

`dz bind` writes `std`'s type for a copied struct whose fields are two to four of one type,
`f32` or `i32`, named `x, y`, `x, y, z` or `x, y, z, w` in that order, with no bit-field:
`Vec2`, `Vec3`, `Vec4`, `Vec2i`, `Vec3i`, and `Quat` for four `f32`s in a struct whose name
says it is a quaternion. Four `i32`s, `std` having no `Vec4i`, `double`s, another order and
any other names stay the binding's own. Every parameter, result, field of the binding's own
structs and constant of one is then `std`'s type, and the conversions `v2_to_c` and
`v2_from_c` are written for it as for the binding's own types, named after the library's
struct; no struct is declared for it, even when the header's is called `Vec2`.

The user asked on 2026-12-20 whether a library's struct could be laid out otherwise, or mean
something else. So the shape is checked by name as well as type, and a value crosses
converted field by field at each call. That holds whatever the library's alignment or
padding (a `Vector4` aligned to 16 is still a `Vec4`), so the draft needs no layout from
libclang. **Narrower than the task asked:** a slice is not handed to C uncopied by the
draft. No binding's recipe uses `spans`, so many vectors reach the draft as a pointer, which
it sets apart as before, the review's text saying that many go to C uncopied only once a
test of the binding holds `sizeof`, `alignof` and a value read back alike, as sdl2's
`layouts_are_sdl_s` does. What a name means, raylib's `Quaternion` being a `typedef` of
`Vector4` and so a `Vec4` here, is the review's (T-0750).

A rerun keeps a library struct the binding already has a type of its own for: `Have`
records them (`own_types`), so a binding that kept raylib's `Vector2` gets no `Vec2` in its
new functions. Reruns over sdl2 0.2.1, raylib 0.3.3 and imgui 0.1.0 add nothing and change
no file. A call to a conversion is named through `convert`, after the library's struct, as
its declaration is; before, it was named after the type as written, which for `std`'s
`Vec2` named a function no one declared (`vec2_to_c`).

Pinned by `a_binding_drafts_std_s_vectors`: each shape that becomes `std`'s and each that
does not, the pointer set apart, a rerun adding nothing, and a program on the draft whose
values cross and come back right in warning-clean C. `a_binding_is_generated_from_a_header`
and `a_binding_follows_its_header`, whose headers declare `Vec2` and `Vec3`, now expect
`std`'s. The site's tour says what the draft does with a vector.

## Where the code is

| What | Where |
|---|---|
| which struct is a vector | `crates/dz/src/bind.rs`, `Gen::std_vector`, `Gen::is_std` |
| where the draft chooses it | `crates/dz/src/bind.rs`, `Gen::generate`, the `own` map |
| what a rerun keeps | `crates/dz/src/bind.rs`, `read_have`, `Have::own_types` |
| what the review did by hand | `dazzle-lang/sdl2` `src/geometry.dz`, 0.2.0 |
| the tests of `dz bind` | `crates/dz/tests/run.rs` `a_binding_drafts_std_s_vectors` and the tests near it |
