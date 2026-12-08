---
id: T-0493
title: An if-expression joining a list element with an integer literal is refused as having no value
milestone: M22
status: open
kind: bug
area: check
---

Found writing T-0492's `game_frames`. An `if` expression whose one arm is an element of a
`List` and whose other is an integer literal, with nothing else to give the literal a type,
is refused, and the message is wrong: it says the expression produces no value.

    fn g(xs: &List<i32>, k: bool) -> i32 {
        let s = if k {
            xs[0]
        } else {
            4
        }
        return s
    }

    error[DZ0501]: cannot bind a value of type `void`
      let s = if k { … }   this expression produces no value
    error[DZ0501]: expected `i32`, found `void`     (at `return s`)

The same with the arms swapped. Accepted, each of them:

- a local and a literal, `if k { x } else { 4 }` with `x: u8`;
- two elements, `if k { xs[0] } else { xs[1] }`;
- the first form with the binding's type written, `let s: u8 = if k { xs[0] } else { 4 }`.

So the join of an indexed element's type with an untyped integer literal fails, and its
failure becomes `void` where it should either be the element's type (the literal takes it,
as it does beside a local) or, if it truly cannot join, a diagnostic that says the arms'
types differ. The first is what spec §10 asks: an integer literal takes its type from its
context, and the other arm is that context, as with a local.

To do: find why an index expression's type does not join with `{integer}` (perhaps it is a
place, or a reference read through `Index`, that `join` does not peel); make it the element's
type; a `typed/` case for each accepted form above and the failing ones; and check that the
message for two arms that really differ names both types.

## Where the code is

| What | Where |
|---|---|
| The join of two arms' types | `crates/dz_hir/src/ty.rs` (`join`) |
| Where an `if` expression's arms are joined | `crates/dz_check/src/` (search `join(` near the `if` expression's checking) |
