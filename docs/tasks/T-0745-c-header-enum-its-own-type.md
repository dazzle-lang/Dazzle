---
id: T-0745
title: A C header's enum is its own type in the C output, so cl takes a pointer to one
milestone: M7b
status: done
kind: bug
area: interop
---

The C output named a C header's enum as a typedef of the integer libclang said holds it,
`typedef uint32_t c__sdl2_SDL_BlendMode;`. MSVC holds every C enum in an `int` and takes a
pointer to one as a type of its own, so SDL's binding, passing `&mode` to
`SDL_GetRenderDrawBlendMode(SDL_Renderer*, SDL_BlendMode*)`, failed `cl /W4 /WX` with C4133,
"incompatible types - from 'c__sdl2_SDL_BlendMode *' to 'SDL_BlendMode *'", on the
`dazzle-lang/sdl2` repository's first CI run (T-0740). GCC and Clang hold that enum in an
`unsigned int`, so they took it.

The fix: a C header's enum is a typedef of the header's own, `typedef enum SDL_BlendMode
c__sdl2_SDL_BlendMode;`, or of the typedef's name where one names an enum with no name of
its own, as a C header's struct already was. Its size and values are the header's on every
compiler, since it is the header's type. A C++ header's is as before: the C output does not
include that header, and the wrapper's C side declares its own.

## Where the code is

| What | Where |
|---|---|
| a C header's enum as C names it | `crates/dz_c/src/types.rs`, `fn foreign_enum_c_name` |
| where an enum's typedef is written | `crates/dz_c/src/types.rs`, `fn define_named`, `ItemSig::Enum` |
| the struct counterpart | `crates/dz_c/src/types.rs`, `fn foreign_c_name` |
