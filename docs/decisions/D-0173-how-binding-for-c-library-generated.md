---
id: D-0173
title: How a binding for a C library is generated and reviewed
status: decided
revised: r297
---

**Revised since, by r297 (the user's call, 2026-12-20):** point 6's vectors are `std`'s. A
struct of the library's that is only a vector, two to four numbers of one type, is `std`'s
`Vec2`, `Vec2i`, `Vec3`, `Vec3i` or `Vec4` in the binding, converted at each call, and a
matrix or a quaternion `std`'s `Mat4` or `Quat`, where the layouts agree: SDL's `SDL_FPoint`
is a `Vec2`, ImGui's `ImVec2` a `Vec2`, raylib's `Vector2` a `Vec2`. A program then has one
vector type, whichever libraries it uses, with no conversion between bindings. A struct
`std` has no type for, a colour, a rectangle, is the binding's own as before. Raised by
SDL 2's binding (T-0740) beside raylib's and ImGui's, which spelt one vector three ways.
The rest is the decision as it was made; the spec is what the language is now.

**Decided 2026-12-15, the user's call (T-0678, T-0679).** A C library that hands out handles
gets a binding, a Dazzle module written once, and `dz bind` writes the first draft of it from
the header. What the draft cannot show to be safe is set apart, and refused where it is
called until a person has reviewed it.

**Why it came up.** T-0678: a program passing SDL's window and GL context through its own
functions was refused (`DZ0436`), since a raw pointer says nothing of what it points at.
Accepting such calls was tried and undone, as it made `kills h` say nothing to a caller.
Listing what each C function does to a pointer in the recipe was weighed and dropped: every
library has its own rules for its handles, named `Unload`, `Free`, `Destroy`, `Close` or
nothing of the kind, and the project file would end up listing much of each library's API.
A binding holds each handle in a struct that owns it (spec §15.2), and that already checks
clean. Writing one by hand for raylib's 600 functions is the cost this removes.

**The rules.**

1. **`dz bind` generates a binding module from a library's header**: a Dazzle function for
   every function the header declares, each calling the library's.
2. **A function is a plain call, which compiles, only when its types show it is safe**: every
   parameter and the result are plain values with no pointer inside (numbers, enums, structs
   of those), or text and buffers, which the recipe's `keeps` and `spans` already check (spec
   §15.1). Most of raylib is this: drawing, input, windows, maths.
3. **Anything else is set apart for review**: a pointer in a parameter or the result, an
   opaque handle, or a struct with a pointer field (raylib's `Image`, `Sound`, `Wave`,
   `Model`, `Font`, `Mesh`). The draft holds no `unsafe` for these, so nothing generated
   looks finished when it is not. Names never decide: they only group the set-apart
   functions by type and suggest, "`UnloadImage` looks like it frees what `LoadImage`
   returns", since a name list misses `sqlite3_finalize` and `fclose`.
4. **A function awaiting review is an error where it is called**, with what is to be decided,
   and the binding still builds, so its safe part is usable from the start. **Checking the
   binding itself lists every function still awaiting review** as warnings, each with what
   is to be decided, so its author never has to find them by reading the code; checking a
   program that uses the binding lists nothing. The review is done when the list is empty.
5. **Programs depend on the binding, and the binding on the library**, so the library's own
   functions cannot be called around it.
6. **The binding has its own types** (the user's call, 2026-12-15): Dazzle structs for the
   library's plain ones, `Vector2`, `Color`, `Rectangle`, which the binding converts at each
   call. So they can have operators and methods, `+`, a hash, `dot`, `normalize`, and the
   binding can wrap `Image` or `Sound` under their own names. A type the binding has no reason
   to copy may be exported from the library as it is (D-0174).
7. **Running `dz bind` again**, as the library changes, adds what is new and marks what
   changed, and never overwrites what a person wrote.

Raylib's `Texture2D` holds only numbers, a GPU id and sizes, so by rule 2 it is plain data
and its functions compile as plain calls, as calling raylib directly does today. Using one
after `UnloadTexture` is a mistake on the GPU, not a use of freed memory; a binding may still
wrap it, as §15.2's `Texture` does.

**The marker's spelling** is `#[review("what is to be decided")]` on the function, proposed
with the first raylib binding (T-0679), where the user sees it in use.

**A binding's names are Dazzle's spelling** (the user's call, 2026-12-15): `DrawText` is
`draw_text`, `GetFPS` `get_fps`, and each function's doc comment ends with the C name it
calls. A type keeps the header's name, `Vector2`, as Dazzle types are written that way too.
