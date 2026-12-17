---
id: T-0739
title: A float literal in an unannotated f32 array, or an if arm beside an f32, is an f64: MSVC's /WX refuses the narrowing, and its #line points lines below
milestone: none
status: done
kind: bug
area: checker
---

Found 2026-12-17 by the raylib binding's CI (`DazzleProjects/raylib`), which builds every
example with msvc at `/WX`: `examples/models` had `let dir = [time.cos(), -1.0, time.sin()]`.

```dz
fn main() {
    let x: f32 = 0.5
    let a = [x.cos(), -1.0]
    print!("{}\n", a[1])
}
```

```c
double t_2 = -1.0;
arr2_f32 a = (arr2_f32){ { t_1, t_2 } };
```

msvc: `warning C4244: 'initializing': conversion from 'double' to 'float'`, an error at
`/WX`, reported on line 5 (the `print!`) rather than line 3. gcc and clang do not warn by
default. `[x.cos(), 1.0]` built, but wrote `1.0` with no `f`, and `if k { x } else { -1.0 }`
was `e = -1.0;`.

The checker typed the array `[2]f32`, but a literal element kept its untyped type, which
`dz_c` lowers as the default, `f64`. A call beside it made `settle_typed` put each element
in a local of the element's own type, `double`. An `if` arm had the same hole for floats:
T-0493 settled an integer literal arm on the other arms' type, not a float one.

The line was wrong because a `#line N` names only the C line after it, and the array was
the third C statement under one.

## Where the code is

| What | Where |
|---|---|
| a literal settled on the type the others gave it | `crates/dz_check/src/check.rs`, `settle_literal_arm` |
| the array literal | `check.rs`, `array_literal` |
| `if` and `switch` arms | `check.rs`, the `If` arm of `expr_inner`, and `switch` |
| elements put in locals | `crates/dz_c/src/lower.rs`, `settle_typed` |
| `#line` printed again per C statement | `crates/dz_c/src/ir.rs`, `Anchor`, `print_stmt` |

## Done (2026-12-17, landed 2026-12-20 as r298)

- `array_literal` settles each element on the element type with `settle_literal_arm`, which
  now takes floats, negated literals of any kind, and arithmetic on literals (each operand
  settled), besides the integer and negated integer it took. An integer element is
  range-checked as an arm's is: `[b, 300]` with `b: u8` is `DZ0502`, where it wrapped to 44.
- An `if` or `switch` arm that is a float literal takes the other arms' type the same way.
- A struct field and a call argument were right already: they have a type to check against.
  A tuple with no annotation has no element type to give, so `(x.cos(), -1.0)` is
  `(f32, f64)` as §2.5 says.
- The C printer writes the `#line` again before every C statement after the first under it,
  except the trace frame's `dz_tf.line = N`, set just before the next `#line`, and a bare
  `{`: each statement a line becomes is on that line to a C compiler and a debugger.
- Spec §5.3 says it, and §21 has r298.
- Tests: `tests/errors/array_literal_element_out_of_range.dz`, `typed/literal_elements.dz`
  and a `typeerrors` case, `a_float_literal_beside_an_f32_is_an_f32_on_its_own_line` (the C
  of each case and the line each C statement is placed on), and the printer's
  `every_statement_a_line_becomes_is_on_that_line`. The repro builds with
  `DZ_CC=cl DZ_CFLAGS=/WX`; with the checker change taken out, msvc names line 3, not 5.
