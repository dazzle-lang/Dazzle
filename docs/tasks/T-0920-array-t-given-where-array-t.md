---
id: T-0920
title: An array of T given where an array of T? is wanted does not build
milestone: M5
status: open
kind: bug
area: checker
filed: 2026-12-22
---

Found with T-0811, which converts a tuple with an optional part. `let xs = [1, 2]` then
`let a: [2]i32? = xs` is accepted by the checker, and the C compiler refuses it: "invalid
initializer". A literal, `let a: [2]i32? = [1, 2]`, is right, since each element is wanted as an
`i32?`.

## What to do

Convert element by element in `coerce` (`crates/dz_c/src/lower.rs`), as its `Ty::Tuple` arm does
part by part, with a loop rather than one expression for each element. Add `Ty::Array` to
`lift::converts` (`crates/dz_check/src/lift.rs`) so that a constant or a default of such a type is
converted too. Test in `tests/run/optional_defaults`.

## Where the code is

- `crates/dz_c/src/lower.rs`: `coerce`
- `crates/dz_check/src/lift.rs`: `converts`
