---
id: T-0622
title: Comparing a value with itself makes clang and gcc warn in the generated C
milestone: none
status: done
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

**Built (2026-12-13).** `DZ0923` warns where `==`, `!=`, `<`, `<=`, `>` or `>=` has one place
on both sides: one local, or one path of fields, parts and dereferences from it (not an
index, which may fail, nor a call). The label says the answer (`always true`, `true unless
it is NaN`); on a float the help gives `x.is_nan()` or `!x.is_nan()`. The C writes a non-float
comparison of a place with itself as its answer, `true` or `false`, where C would compare
with its own operator (numbers, `bool`, `char`, pointers, enums, plain functions, a trait
object's data); a float's stays as written, which neither clang nor gcc warns about, and a
type whose `==` is a function is called as before, since that function may say anything.
`tests/errors/self_compared.dz` holds the warning; `tests/run/self_compared` the answers,
NaN's included, with the run tests' check that the C compiler warned of nothing; §11.1 says
it.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs` | `binary`, `same_place`, `warn_self_compared` |
| `crates/dz_c/src/lower.rs` | the comparison arms of the binary lowering (`sym_or_answer`), `same_place` |
| `crates/dz_diag/src/codes.rs`, `explain/check.md` | `SELF_COMPARED`, DZ0923 |

**Settled (2026-12-13, the user):** the first way. Dazzle warns on the Dazzle line, as
Clippy's `eq_op` does (rustc says nothing); for a float, the help says `x.is_nan()`, since
`x != x` is C's way to ask. The C is written so the C compiler does not warn.
