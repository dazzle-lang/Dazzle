---
id: T-1371
title: A trait's own method named as a number's built-in one called the built-in one
milestone: M22
status: done
kind: bug
area: codegen
priority: high
filed: 2026-12-26
---

**Critical.** Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. Valid code that compiled to another program, with no message.

```dz
trait Meter {
    fn clamp(&self, lo: i32, hi: i32) -> i32
}
impl Meter for i32 {
    fn clamp(&self, lo: i32, hi: i32) -> i32 { return 50 }
}
fn read<T: Meter>(x: T) -> i32 { return x.clamp(0, 10) }   // read(7) was 7
```

A `lerp` of the trait's own, with a `&Self`, was a C error.

## Cause

The checker had the right answer: the call names the trait and the method. The C backend chose what a call of a trait's method on a
number, `bool`, `char`, text or enum becomes by the method's **name**, whatever trait it was of: `hash`, `cmp`, `eq`, the operators' `add`
to `ne`, and every method of `Number`, `Integer` and `Float`. A bound, a call by the trait's name (`Meter::clamp(&x, …)`) and a trait's
default body all took that path. A trait object did not. Two more of the same kind:

- **A list's arena was reset by any `clear`.** A private `List` field whose owner keeps an arena for it (spec §14.6) had the arena reset after
  a call of a method named `clear`, a trait's own too, which freed what the list still held: safe code that read freed memory.
- **A trait object's slot named as a macro of C's headers** did not compile: `max` and `min` with `<stdlib.h>` on Windows, `trunc` and
  `fabs` with the bundled TCC. So with a field holding a function.

## Built

- What a method becomes is chosen by name only where the trait is `std`'s and the type implements it itself (`builtin_implements`).
- The arena is reset by the container's own `clear` alone.
- A call through a slot or a field is written `(x.vt->max)(…)`, which no macro with arguments takes.

`x.clamp(…)` on a concrete `i32` where a trait in scope has one too is the number's own, as before: a type's own method wins over a trait's (§7.6).

## Left

- `push` by a trait on a field with an arena: T-1376, in `dz_flow`.
- A text or a slice as a trait object: T-1377.

## Where the code is

| What | Where |
|---|---|
| the call, and what is built in | `Callee::Method` in `crates/dz_c/src/lower/calls.rs`; `primitive_trait_call` in `lower/coerce.rs`; `num_call` in `num.rs` |
| the arena's reset | `ExprKind::Call` in `crates/dz_c/src/lower/exprs.rs` |
| a call through a slot | `Expr::CallPtr` in `crates/dz_c/src/ir.rs` |
| the test | `tests/run/own_trait_methods`: a trait of 125 of the built-in names, on 17 types, by a bound, an object, a default and the trait's name |
