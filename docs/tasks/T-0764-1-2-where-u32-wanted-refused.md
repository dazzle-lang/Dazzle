---
id: T-0764
title: `&[1, 2]` where a `&[]u32` is wanted is refused as `&[2]i32`, though `[1, 2]` is accepted
milestone: M3
status: done
kind: bug
area: checker
---

Found 2026-12-20 writing T-0763's `FontConfig` in the imgui binding, whose glyph ranges are a
`&[]u32`. An array literal behind `&` does not take its elements' type from what is wanted,
so valid code is refused:

```dz
fn total(xs: &[]u32) -> u32 {
    let mut t: u32 = 0
    for x in xs {
        t += x
    }
    return t
}

fn main() {
    println!("{}", total([1, 2]))    // accepted: the literal is two `u32`s
    println!("{}", total(&[1, 2]))   // error[DZ0501]: expected `&[]u32`, found `&[2]i32`
}
```

The binding writes its ranges without the `&`, which works. But `&[…]` is what a C, Rust
or Zig programmer writes for a slice of a literal, and a field default or an argument
spelled that way is refused with a type the program never wrote.

**What it would take.** Where `&[…]` (or `&mut [...]`) is checked against a wanted `&[]T`,
`&[N]T` or `[]T`, the literal is checked against `[N]T`, as the bare literal already is, so
its untyped elements take `T` (§5.3, r298's rule for array elements). Then the `&[N]T` it
makes is accepted where the slice is wanted, as an array's reference already is. A test in
`tests/workspace/typed/` beside r298's array cases, and one in `typeerrors/` that `&[300]`
where a `&[]u8` is wanted is still DZ0502.

## Where the code is

| What | Where |
|---|---|
| a `&` of an expression, checked against what is wanted | `crates/dz_check/src/check.rs`, the `ExprKind::Ref` arm of `expr_inner` |
| an array literal's elements typed by what is wanted | `crates/dz_check/src/check.rs`, the `ExprKind::Array` arm (T-0739) |

## Done (2026-12-21, r302)

An array literal behind `&` is checked with the wanted slice as its context, so its elements
take the slice's type; a wanted `&[N]T` already reached it. The tests are
`referenced_literals` in `typed/`, `referenced_literal_out_of_range` in `typeerrors/`, and
`tests/run/literal_slices`. A literal passed where a `(&[]u32)?` is wanted is still refused,
with the `&` and without it.
