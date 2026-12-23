---
id: T-0920
title: An array of T given where an array of T? is wanted does not build
milestone: M5
status: done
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

## Done (2026-12-23)

`coerce` in `crates/dz_c/src/lower.rs` has an arm for an array wanted with another element type: a
new array filled by a loop, each element converted as it would be alone, so an array of arrays or
of tuples is too. `lift::converts` answers for one, so a constant, a static, a field's default and a
parameter's are converted where they are declared.
Test: `tests/run/optional_defaults`.
