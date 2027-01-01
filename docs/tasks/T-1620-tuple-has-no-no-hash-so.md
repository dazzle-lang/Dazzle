---
id: T-1620
title: A tuple has no == and no hash, so (x, y) cannot key a map
milestone: none
status: done
kind: feature
area: checker
filed: 2027-01-01
---

`HashMap<(i32, i32), Tile>` is `DZ0531`: a tuple is neither `Hash` nor `Eq`, and `a == b` of two tuples is `DZ0531` too. A grid keyed by its place wants it, and
today needs a struct of its own with two impls, or one number made of two. Spec §11.1 refuses it on purpose: "A slice and a tuple have no `==`".

**Done 2027-01-01** (r555, D-0287, `tests/run/tuple_compare`, `tests/errors/tuples_not_compared`). `==` is written out part by part where it is checked, as an array's is, so a float's is the
operator's. `Eq` and `Hash` are two implementations in `std`, over a pack: they serve a tuple of any length. A million `(i32, i32)` keys put in a map and 2.25 million looked up take as long as with a struct of two fields and its
own `Eq` and `Hash` (40 to 51 ms against 40 to 55, `--release`, Windows).

An array as a key, `[2]i32`, and an optional's `==` are as they were: nobody asked.

| What | Where |
|---|---|
| `==` of an array, which a tuple's would follow | `crates/dz_check/src/check/array_eq.rs` |
| A tuple's `Eq` and `Hash` | `crates/dz_project/src/std/core/tuples.dz` |
