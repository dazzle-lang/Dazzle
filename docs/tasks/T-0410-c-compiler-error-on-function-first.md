---
id: T-0410
title: A C compiler error on a function's first line is placed at the function before it
milestone: none
status: open
kind: bug
area: codegen
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), while confirming [T-0404](T-0404-c-struct-with-no-name-its.md).

**What it is.** In the C output a function's definition line has no `#line` before it; the
first `#line` comes inside its body:

```c
bool tri__item6(struct Event* ev) {
#line 2 ".../src/main.dz"
    return ...;
```

So a C error on that line takes the location of the last `#line` before it, which is the
previous function's, here `std/text/string.dz:231`: "conflicting types for 'tri__item6'"
was reported inside `String::set_len`.

**Why it matters.** Only for a C error in generated code, which is already a compiler bug
(invariant 7). But it then points whoever investigates at the wrong file. Low priority.

**What it would take.** Compiler work only: emit the function's own `#line` before its
signature, in `dz_c`'s lowering where a function's statements begin, and the prototype's
too. A check in `dz_c`'s tests that every function definition is preceded by a `#line`.

## Where the code is

| What | Where |
|---|---|
| `#line` printing | `print_stmt`, `Stmt::Line`, `crates/dz_c/src/ir.rs` |
