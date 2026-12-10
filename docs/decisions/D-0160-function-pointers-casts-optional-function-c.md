---
id: D-0160
title: "Function pointers: casts, the optional function, and C typedefs"
status: decided
---

**Decided by the user in T-0094** (`fn` is never null, 2026-10-24; the rest 2026-12-06).
Built 2026-12-10 (r243). Spec §5.4, §10.6, §15.2.

**The problem.** A Dazzle function could be stored in a `fn` type, called through it and
handed to C, and nothing else a C programmer does with function pointers worked. A loader's
result, `dlsym`'s, `GetProcAddress`'s or SDL2's `SDL_GL_GetProcAddress`'s `void*`, could not
become a function, so an agent writing an SDL2 + OpenGL game wrote a C file to cast it. A C
typedef naming a function pointer's type, `PFNGLCLEARPROC`, could not be named.
`(fn(i32) -> bool)?`, as §20 spells an optional function, parsed as a tuple of one.

**The resolution.**

1. **`fn` is never null**; `(fn…)?` is the nullable one, C's pointer with `none` as null.
   Every C function pointer imports as `(fn…)?` (T-0381). There is no `null` literal for
   functions: `none` is how a missing one is written.
2. **A function type to and from a raw pointer is a cast inside `unsafe`**: `p as fn(i32)
   -> i32`, `f as ^void`, and `p as (fn(i32) -> i32)?`, which is `none` for a null address.
   It is the programmer's promise that the address is that function, as `p as ^T` is for
   data, and as C's `dlsym` and Rust's `transmute` are. A closure, `view fn`, is two words
   and no address, so it takes no part. One function type becomes another through `^void`.
3. **A C function-pointer typedef imports as a name for its `fn` type**, `c::AddProc`,
   which is the `(fn…)?` any C function pointer is. A variadic one has no `fn` type and is
   left out.
4. **`(T)` groups `T`** where a `?` follows it, so `(fn…)?` is an optional function; this
   was a parser bug, fixed with it.
