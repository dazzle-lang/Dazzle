---
id: D-0235
title: A function pointer that came from C
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-30](../audit-game-2026-12-24.md#game-30).

**A function pointer that C gave is called in `unsafe`.** Nothing says that it is of the type its declaration has, and every loader (`dlsym`, `SDL_GL_GetProcAddress`) returns one that is not. A Dazzle function, or a closure, given to C and called in Dazzle is as before. This breaks programs that call one in safe code.

**Built 2026-12-24** (T-1130). Only the type can carry it, since a value goes from a C result into a
local, a struct, a `List` and a generic: `unsafe fn(…)`, §5.4. What the decision did not say, and what
was chosen:

- **A C global, and a macro naming one, count**: every OpenGL function through glad is called in
  `unsafe`. They are what a loader filled.
- **A field of a C struct counts whoever filled it**: a Dazzle function stored in one and read back is
  an `unsafe fn(…)`, since the field may have been written by C.
- **A header's typedef, `c::Proc`, is C's type, an `unsafe fn(…)`**, so `p as c::Proc` in `unsafe` still
  gives one to call in `unsafe`. The type written out, `p as (fn(f32))?`, gives a plain one.
- **What a C program passes to an `#[export]` function is as the function declares it**: the C compiler
  held it to the header Dazzle wrote. The function may declare an `unsafe fn(…)`.
- **An `unsafe fn` named as a value is one too.** It was a plain `fn`, whose call needed no `unsafe`: the
  same hole, without C. So is a C function that `keeps`, `frees`, is given text it may keep, or has a
  `nonnull` parameter.

**The owner said yes, 2026-12-24, for later** (T-1196): a cast to a header's typedef, `unsafe { p as gl::PFNGLCLEARPROC }`, is
the one time it is vouched for, and gives a function that is safe to call. A loader written in Dazzle then holds typed functions
with no signature written by hand. The typedef has to name another type there than the one C's own declarations have. Until it is
built the cast gives an `unsafe fn(…)`.
