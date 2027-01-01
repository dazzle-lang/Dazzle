---
id: T-1620
title: A tuple has no == and no hash, so (x, y) cannot key a map
milestone: none
status: open
kind: feature
area: checker
filed: 2027-01-01
---

`HashMap<(i32, i32), Tile>` is `DZ0531`: a tuple is neither `Hash` nor `Eq`, and `a == b` of two tuples is `DZ0531` too. A grid keyed by its place wants it, and
today needs a struct of its own with two impls, or one number made of two. Spec §11.1 refuses it on purpose: "A slice and a tuple have no `==`".

**The user's to decide.** If yes: a tuple whose parts all have `==` has it, part by part, as an array has (§11.1), and is `Eq` and `Hash` where
every part is, which an array is not today. An optional as a key (`i32?`) is refused the same way, and a slice's `==` goes with the question.
No order (`<`) is asked for.

| What | Where |
|---|---|
| `==` of an array, which a tuple's would follow | `crates/dz_check/src/check/array_eq.rs` |
| What a map's key needs | `crates/dz_project/src/std/collections/key.dz` |
