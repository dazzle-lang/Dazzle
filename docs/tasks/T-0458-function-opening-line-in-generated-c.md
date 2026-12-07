---
id: T-0458
title: A function's opening line in the generated C points into std's sources
milestone: M12
status: done
kind: bug
area: codegen
---

**Done 2026-12-07.** `Lower::decl_line` writes `#line` for the declaration before each
function's signature. Clang now reports the recursion above at `main.dz:1`.
`generated_c_carries_line_directives_back_to_dazzle` checks that `main`'s signature has a
`#line` of its own, and the `hello_c` snapshot shows it.

**Needs no input.** Found 2026-12-07 while building T-0393. Clang reported a program's own
unconditional recursion at `std/text/string.dz:231:33`, a line of `std`'s `String`, not at
the program's `fn depth`. GCC, which reports the same warning at the call, named the right
line.

**What is wrong.** `dz_c` writes a `#line` before each statement of a body, but none before
a function's signature. The signature and the opening brace inherit the last `#line`
written, which is the previous function's last statement in the same C file, here
`std_String__start`'s in `ovf.c`:

```c
static DZ_INLINE uint8_t* std_String__start(std_String* self) {
#line 224 ".../std/text/string.dz"
    uint8_t* r_3;
    ...
}

uint64_t ovf__depth(uint64_t n) {          // still std/text/string.dz, about line 231
#line 2 ".../src/main.dz"
    return ...;
}
```

Anything a C compiler says about a function as a whole (an unconditional recursion, an unused
parameter, a missing return) points at the wrong file. A C error is a compiler bug
(invariant 7), but the place it is reported at is what someone debugging that bug reads
first. A debugger's breakpoint on the function's first line is placed wrong for the same
reason.

**The fix.** Write `#line <the declaration's line> "<its file>"` before each function's
signature, as each statement already gets one. A test in `dz_c` holds that each emitted
function's signature has a `#line` for its own declaration before it.

## Where the code is

| What | Where |
|---|---|
| A statement's `#line` | `crates/dz_c/src/lower.rs`, `line_of`; printed by `Stmt::Line` in `ir.rs` |
| A signature's `#line` | `crates/dz_c/src/lower.rs`, `decl_line`, called where a function's `def` is assembled |
| The tests | `crates/dz/tests/run.rs`, `generated_c_carries_line_directives_back_to_dazzle`; `run__hello_c.snap` |
