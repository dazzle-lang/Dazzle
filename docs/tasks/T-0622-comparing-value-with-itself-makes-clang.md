---
id: T-0622
title: Comparing a value with itself makes clang and gcc warn in the generated C
milestone: none
status: open
kind: bug
area: codegen
---

`x == x` on an `i32`, or `f == f` on a function value, is written to C as it is, and both
clang and gcc warn: "self-comparison always evaluates to true [-Wtautological-compare]",
pointing through `#line` at the Dazzle line. Invariant 7 says the generated C is
warning-clean, so a C warning is a compiler bug, never the program's. Found while building
T-0612, on 2026-12-12; it is as old as comparison.

```dz
fn main() {
    let x = 3
    println!("{}", x == x)
}
```

Two ways out, and the first is the user's call: Dazzle warns about it itself, as a lint on
the Dazzle line, and the C is written so the C compiler does not (comparing the operand with
a copy, or folding a comparison of a place with itself to its answer, `true` or `false`,
which also holds for a NaN, since `x == x` on a float is false then); or the C alone is
written so it does not warn, and nothing is said. CI does not catch it today because the
linux, macos and windows rows do not build with `-Werror` (T-0607).

| Where | |
|---|---|
| `crates/dz_c/src/lower.rs` | where a comparison of two values is lowered, `Ty::Int(_)` and the rest to `Expr::binary` |

**Settled (2026-12-13, the user):** the first way. Dazzle warns on the Dazzle line, as
Clippy's `eq_op` does (rustc says nothing); for a float, the help says `x.is_nan()`, since
`x != x` is C's way to ask. The C is written so the C compiler does not warn.
