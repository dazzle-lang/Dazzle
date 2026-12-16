---
id: T-0730
title: % on f32 or f64 is accepted, then emitted as C's integer %, which no C compiler takes
milestone: none
status: open
kind: bug
area: backend
---

Found writing the cgltf binding's shape-key example (`dazzle-lang/cgltf`,
`examples/shapekeys`, 2026-12-16): a blink every four seconds, `let at = t % 4.0` on an
`f32`, passes `dz check` and then fails to compile:

```dz
fn main() {
    let t: f32 = 9.5
    println!("{}", t % 4.0)
}
```

```
tcc: error: invalid operand types for binary operation
```

The C is `t % 4.0f`. C's `%` takes integers only, so gcc, clang and MSVC refuse it as TCC
does. A C error in generated code is the compiler's bug (invariant 7). No test anywhere
uses `%` on a float, and nothing in `dz_c` emits `fmod`.

The checker and the traits disagree: `check.rs`'s arm for `Add | Sub | Mul | Div | Rem`
takes any numeric operands, but `impls.rs` implements the `Rem` trait for integers alone
(`"Rem" => matches!(t, Ty::Int(_))`), and `/=`, `%=`'s checks speak only of integers. The
spec does not say: §5.1's table names `a % 0` for integers, §11 lists `%` with `*` and `/`.

**Which is meant is the user's call:**

- **Float `%` is the remainder, as C's `fmod` and Rust's `%` on floats:** truncated, with
  the dividend's sign, `-1.5 % 1.0 == -0.5`, NaN for a divisor of 0. `dz_c` emits
  `fmodf`/`fmod` (`<math.h>`), `Rem` is implemented for floats too, and §5.1 says so.
- **Float `%` is refused:** a new `DZ05xx` at the operator, with a `help:` naming
  `x - (x / y).floor() * y` or a `std` function, a case in `typeerrors/`, and §11 says `%`
  is for integers.

Either way, a `tests/run` program (or a `typeerrors` case) pins it on every compiler.

## Where the code is

| What | Where |
|------|-------|
| The checker's arithmetic arm, which takes a float `%` | `crates/dz_check/src/check.rs`, `Add \| Sub \| Mul \| Div \| Rem` (about line 7312) |
| The `Rem` trait, integers only | `crates/dz_check/src/impls.rs` (about line 981) |
| The C it emits | `crates/dz_c/src/lower.rs`, binary operators |
| The workaround the example uses | `dazzle-lang/cgltf`, `examples/shapekeys/src/main.dz`, `fn wrapped` |
