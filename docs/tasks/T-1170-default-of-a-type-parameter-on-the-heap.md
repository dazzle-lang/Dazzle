---
id: T-1170
title: The default of a type parameter, `let x: T`, goes on the heap, and `#[no_heap]` refuses it
milestone: M22
status: done
kind: bug
area: placement
filed: 2026-12-25
---

`fn churn<T>() { let x: T }`, called as `churn<P>()` with a plain `struct P { pub n: i32 = 0 }`:

- `dz placements --heap` said `T{…}  heap: a copy the check does not follow`, though a `P` has no memory of its own;
- marked `#[no_heap]`, it was refused (`DZ0437`) for the same reason, at any `T`, an `i32` too.

What `T` allocates in its default was then on the heap, where a `let x: P` puts it in the scope's region. It was safe and slower.
`let x: [1]T` and `let x: Held<T>` were right. Found while writing T-1160's test, whose program uses `[1]T` for that reason: the
placement tests hold that the check refuses nothing the proposer places.

## Built

The proposer has made `let x: T` a site since T-0566, and the check of regions never visited it, since the walk has nothing to
follow in a default. It is a value built there now, in its placement, as a call's result or a literal is, and is held to the same rules
where it goes from `x`.

A `T` that is returned is still on the heap, as a generic function is given no placement for a plain `T`.

The C of all 19 programs of `tests/bench_programs` is the same from the compiler before and after, on Windows (the comparison of
`tools/bench_ab.py`, over `dz c --release`), so nothing was timed. The snapshot of what the corpus sends to the heap has no line changed.

## Where the code is

| What | Where |
|---|---|
| the check's side | `ExprKind::Defaults` in `crates/dz_flow/src/ties/body/exprs.rs`, and the last loop of `analyse_regions` in `ties/body.rs` |
| what makes it a site | `placed_defaults` in `crates/dz_flow/src/placement.rs` |
| the tests | `a_type_parameters_default_is_placed_as_its_types_would_be` in `crates/dz_flow/tests/placement/blocks.rs`, `at_default` in `tests/run/no_heap` |
