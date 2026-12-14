---
id: T-0410
title: A C compiler error on a function's first line is placed at the function before it
milestone: none
status: done
kind: bug
area: codegen
---

**Done 2026-12-14.** The function's own signature was fixed by T-0458 the next day. What was
left is C written for a declaration outside its body, which still took the previous
function's `#line`: 51 functions in `hello`'s `std.c`, namely the `__fail` and `__message`
helpers lifted out of a body, an out form's wrapper, and a static's getters. Each now
carries its declaration's `#line` (`Gen::decl_line`). The glue's own functions, which have
no Dazzle source, get a `#line` back to `dz_glue.c`'s own lines (`here_lines` in
`pieces.rs`). Prototypes needed nothing: each file writes them before its first `#line`, so
they are placed in the generated file itself.
`generated_c_carries_line_directives_back_to_dazzle` checks every definition of four files.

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
| A declaration's `#line` | `Gen::decl_line`, `crates/dz_c/src/lib.rs`; used by `Lower::function` (lifted helpers, the wrapper) and `static_place` in `glue.rs` |
| Helpers keep it | `split_helpers` in `lib.rs`; the helper loop of `assemble` in `pieces.rs` |
| The glue's own lines | `HERE`, `here_lines`, `crates/dz_c/src/pieces.rs` |
| The test | `generated_c_carries_line_directives_back_to_dazzle`, `crates/dz/tests/run.rs` |
