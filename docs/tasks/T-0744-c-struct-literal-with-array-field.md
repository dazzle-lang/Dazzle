---
id: T-0744
title: A C struct literal with an array field emits C that does not compile
milestone: M7b
status: done
kind: bug
area: interop
---

A literal of a C header's struct that gives an array field a value emits C that no compiler
takes, which invariant 7 makes a compiler bug. Found writing the SDL 2 binding (T-0740):

```dz
return native::SDL_RendererInfo{
    name: null, flags: 0, num_texture_formats: 0,
    texture_formats: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    max_texture_width: 0, max_texture_height: 0,
}
```

`SDL_RendererInfo`'s `texture_formats` is C's `Uint32 texture_formats[16]`. The C emitted
initialises it with Dazzle's own array struct, which is no C array:

```c
*dz_out = (struct SDL_RendererInfo){ .name = NULL, ..., .texture_formats = (arr16_u32){ { 0u, ... } }, ... };
```

gcc: `incompatible types when initializing type 'unsigned int' using type 'arr16_u32'`. `dz
check` passes it; only `dz build` fails, in C.

The field of a C struct is the C array itself, so its initialiser is the brace list alone,
`.texture_formats = { 0u, ... }`, or, for a value that is not a literal, the field is left
out of the compound literal and copied in after with `memcpy`.

The binding works round it by not writing a literal (`let mut c: native::SDL_RendererInfo`,
which SDL fills in); once this is fixed, `sdl2`'s `src/render.dz` may go back to one.

## Done (2026-12-20)

One way for every value, the second the paragraph above names: a literal of a C header's
struct (or a C++ class's mirror) leaves an array member it gives out of the compound
literal, so C zeroes it, builds the rest in a local, and copies the member in after, out of
Dazzle's array struct: `memcpy(&lit.formats, f.v, sizeof lit.formats)`. A value that is
more than a name goes in a local of its own first, before the literal, so it is evaluated
where it is written. A literal that sets no array member is the compound literal as before.
Pinned by `a_c_struct_literal_gives_its_array_member_a_value` (a literal array, a
parameter, and the member left out), warning-clean on gcc and clang at `-Werror`.

Not done: `sdl2`'s `src/render.dz` keeps its workaround. Going back to a literal would make
the binding need a `dz` newer than this fix, for no change a program sees, so it waits for
the binding's next release that needs a newer `dz` anyway.

## Where the code is

| What | Where |
|---|---|
| A struct literal lowered | `crates/dz_c/src/lower.rs`, `fn struct_lit` |
| Its test | `crates/dz/tests/run.rs`, `a_c_struct_literal_gives_its_array_member_a_value` |
| What a C header's array field is | DZ0707's check, `crates/dz_check` (a C array member is not a value) |
| The workaround it lets go | `../sdl2/src/render.dz`, `RendererInfo` |
