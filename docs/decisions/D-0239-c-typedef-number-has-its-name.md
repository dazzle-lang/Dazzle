---
id: D-0239
title: A C typedef of a number has its name
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-46](../audit-game-2026-12-24.md#game-46).

**A typedef of a number is imported as an alias of the type it is on the target**: `gl::GLsizeiptr` is `i64` on a desktop and `i32` on the web, and `n as gl::GLsizeiptr` is right on both.

**Built 2026-12-24** (T-1134). What was chosen where this is silent:

- **`GLsizeiptr` is `isize`, not `i64`**, where the header writes `ptrdiff_t`: §15.2 already reads C's
  `size_t` and `ptrdiff_t` as Dazzle's, and an alias is the type a parameter of it has. It is as wide.
- **A tag of the same name has the name**: `enum Flags { … }; typedef int Flags;` is legal C, and the enum
  is what the header's fields are read as. The number is `i32` there, as it was.
- **A typedef of a data pointer has none still**, `typedef void *HANDLE;`: the decision is of numbers.
