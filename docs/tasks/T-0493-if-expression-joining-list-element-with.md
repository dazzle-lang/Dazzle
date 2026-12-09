---
id: T-0493
title: An if-expression joining a list element with an integer literal is refused as having no value
milestone: M22
status: done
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

## Done (2026-12-09)

The cause: `xs[0]` on a `List` is a call to its `index`, a `&u8`, which `let x = xs[i]`
reads as the element's value (D-0140) but an `if` arm did not. No literal joins a `&u8`, and
an `if` whose arms do not join was given `void`, silently, which the `let` then refused.

The user's call (2026-12-09): an arm reads the element as `let` does, D-0140 extended (r232).

- An `if` or `switch` arm, or a block, whose value is wanted and that nothing gives a type
  takes the element's value when it reads one through `Index` (`read_element`, shared with
  `let`): plain data copied, anything else `DZ0403` with `&` offered.
- Arms that do not join where a value is wanted are `DZ0501` at the arm that differs, naming
  both types (`join_arms`); an `if` used as a statement still takes arms of any types.
- Found on the way, older than this: a literal arm never learned the type its `if` settled
  on, so `if k { x } else { 300 }` with `x: u8` was accepted and gave 44. A literal arm, or
  a negated one, now takes the joined integer type and is range-checked (`DZ0502`), through
  nested `if`s and blocks (`settle_literal_arm`).
- `game_frames` writes its flow step as the `if` it first tried; same checksum.

Tests: `tests/errors/if_arms_disagree.dz` (DZ0501), `if_arm_copies_element_not_plain.dz`
(DZ0403), `if_arm_literal_out_of_range.dz` (DZ0502); `typed/src/element_reads.dz` has
the accepted forms (a literal either side, two elements then changed, a `switch`, a block,
`-128` beside an `i8`) and `typeerrors` one of each refusal.

## Where the code is

| What | Where |
|---|---|
| The join of two arms' types | `crates/dz_hir/src/ty.rs` (`join`) |
| An `if`'s and a `switch`'s arms joined | `crates/dz_check/src/check.rs` (`ExprKind::If`, `fn switch`, `join_arms`) |
| An arm's element read | `check.rs` (`read_element`, called from `block_valued`; `element_read` for `let`) |
| A literal arm typed and range-checked | `check.rs` (`settle_literal_arm`); `build.rs` (`block_tail`) |
