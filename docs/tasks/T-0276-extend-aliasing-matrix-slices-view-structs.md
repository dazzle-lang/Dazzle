---
id: T-0276
title: "Extend the aliasing matrix: slices, view structs, tuples, receivers, generic callees, nested blocks"
milestone: M19
status: done
kind: feature
area: testing
---

The aliasing matrix (T-0274, `crates/dz_driver/tests/aliasing.rs`) found three holes the first
time it ran, so what it does not try is where the next ones are likely to be. It tried ten
pairs, all `List<i32>` places, against eight uses.

**Done 2026-11-28.** The second argument is now any of nine kinds (`KINDS`): a list, a slice,
an `Rc`, a `Weak`, a `Box`, an array, a struct, a tuple and a view struct, each with the reader
functions written for it. 31 pairs against 15 uses, 465 cases:

- **Pairs added:** a slice of the list, `xs[..]`, a slice of another, of the element and of
  another element; a struct, a tuple and an array beside their part, and beside another; a
  tuple's parts; an array's elements, by constant and by index; a `Box`'s value beside the
  `Box`; the value in an `Rc` beside a `Weak`; a view struct beside what it views, and beside
  another list.
- **Uses added:** a kill and a write through a method's receiver (an `impl` of a trait for
  `List<i32>`); a kill in a generic callee; a kill through a function value; a function that
  passes its parameters on to one that `lends`; a block inside a block's call; a loop inside a
  block's call.

It found four holes, all fixed the same day:

1. **A slice beside its list** was never kept apart, in every use: `grow(&mut xs, &xs[0..1])`
   ran, the push freed the items, and the slice read freed memory under AddressSanitizer. The
   checker writes `&` of a slice where a slice is wanted as `*&s`, and the ties walk's `Deref`
   kept only where `s` was, not what it viewed. `Ref` now records what a view it refers to
   views (`pointees`), and `Deref` of it keeps them.
2. **A view struct beside what it views**, `&look` of `Look(&xs)` beside `&mut xs`: `&look`
   stood for the local, not for `xs`. A `&` of a place that is itself a view now carries what
   it views as well (`Ref` in `expr`, `!mutable` only).
3. **A `parallel for` reading its container by another name**: `let r = &mut xs` looped over
   while the body reads `xs`, a `Box`'s value looped over while the body reads the `Box`, and a
   view struct of the list read in the body. `dz_check` compares the body's reads with the
   subject by name; the ties walk now records each outside local a pass reads and refuses one
   that reaches the written elements (`pass_alias_reads`, DZ0433). ThreadSanitizer reported the
   first as a data race.
4. **A tuple's part as a loop's subject**, `parallel for &mut x in t.0` reading `t`: the
   checker's `field_path` had no `TupleIndex` arm.

And one false refusal, T-0281, in `KNOWN`: a slice of a writable list is always `cut_mut`, so
two calls reading `ys[0..1]` in one block conflict.

**Left out**, since every first argument is a `List<i32>` place: a value reached through
`&mut self` beside a field of `self` (a method of the struct, not of the list), a `&self`
receiver, and T-0275's cases, where the analysis gives up. A pair or use for any of these
needs a first argument of another type.

## Where the code is

| Piece | Location |
|---|---|
| The matrix | `crates/dz_driver/tests/aliasing.rs`: `KINDS`, `PAIRS`, `USES`, `KNOWN`, `SETUP` |
| `&` of a view, and `*&` | `crates/dz_flow/src/ties/body.rs`: the `Ref` and `Deref` arms of `expr`, `Analysis::pointees` |
| A pass reading its container by another name | `crates/dz_flow/src/ties/body.rs`: `PassFrame::reads`, the `Local` arm of `expr`, `pass_alias_reads`, `place_root`; reported in `report.rs` (`pass_alias_reads`) |
| A tuple part as a loop's subject | `field_path` and `reads_written` in `crates/dz_check/src/check/parallel_for.rs` |
| The regression programs | `tests/errors/kill_beside_a_slice_of_it.dz`, `kill_beside_a_view_of_it.dz`, `parallel_for_reads_its_container_by_another_name.dz` |
