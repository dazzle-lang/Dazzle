---
id: T-0421
title: C's text that never dies cannot be a const &str, even in unsafe
milestone: M12
status: done
kind: design
area: interop
---

**The user's decision.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 4 of its report.

**What it is.** A C function that returns text that never dies, `glGetString`,
`SDL_GetPlatform`, a library's version string, gives a `^cstr`. Dazzle can view it as a
`&str` inside `unsafe` (`p as &str`), but that view is tied to nothing, so a function cannot
return it (DZ0571). The type for text that never dies is `const &str` (§5.3), and
`unsafe { p as const &str }` is DZ0511:

```dz
#[main_thread]
fn version() -> const &str {
    return unsafe { gl::glGetString(gl::GL_VERSION) as const &str }   // DZ0511 today
}
```

The agent's case, `SDL_GetError`, is **not** one: SDL overwrites that text on the next
error, so copying into a `String` is right, and stays right whatever is decided here.

**Why it matters.** Small. Without it, such text is copied into a `String` on every call,
or held as a `^cstr` and measured at each use.

**What it would take.** A language change (a §21 row, a `D-NNNN`). Options:

1. **Allow `p as const &str` (and `as const &cstr`) inside `unsafe`**, measuring the text
   once, the `unsafe` vouching that it never dies and is never changed. Cheap, and the same
   kind of promise as `bytes as &str` skipping the UTF-8 check.
2. **A recipe or header attribute saying a function's result is static text**, so the
   import types it `const &cstr` and no `unsafe` is needed. Safer to use, but someone has to
   write it per function.
3. **Leave it**: copying is cheap and the cases are few.

`check_cast` in `crates/dz_check/src/check.rs` is where option 1 goes; the C output is the
same `{ ptr, byte_len }` as `p as &str` makes.

**Decided 2026-12-06 (the user):** neither the cast nor leaving it. **The recipe names the functions whose text never dies** (a key such as `static_text = ["glGetString", "SDL_GetPlatform"]`), and the import types their result `const &str`, so no `unsafe` and no cast is written. The user's point: a cast would also let `SDL_GetError`'s text, which SDL overwrites, be called static. A function not named still returns `^cstr`, copied into a `String` or viewed in `unsafe`.

**Done 2026-12-10 (r245).** A recipe's `static_text` lists the functions, whose result imports as `const &str`; a name the headers lack or a function not returning text is `DZ0004`. `tests/run/static_text`.
