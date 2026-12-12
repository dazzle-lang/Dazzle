---
id: T-0620
title: Floats are Eq and Ord though NaN breaks both, as it breaks Hash
milestone: none
status: open
kind: design
area: language
---

§11.2: "Every integer and float is `Eq`, `Ord`". §14.2: "Floats do not implement `Hash`,
since `NaN != NaN` would break that promise." The same reason breaks `Eq` (a value not equal
to itself) and `Ord` (no total order): `xs.sort()`, `max` and a `BinaryHeap` over floats that
hold a NaN give orders that depend on where the NaN was, and a generic `T: Ord` cannot rely on
what `Ord` says.

Rust makes floats only `PartialEq` and `PartialOrd`, and adds `total_cmp`.

**To settle (the user's call):** make a float's `Ord::cmp` IEEE 754's totalOrder (NaN sorts
after everything, `-0.0` before `0.0`) while `<` and `==` stay IEEE; or take `Eq` and `Ord`
away from floats and give them `total_cmp`. Language change: a §21 row.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `docs/spec/11-operators.md`, §11.2 | the rule |
| `docs/spec/14-memory-and-allocators.md`, §14.2 | why floats are not `Hash` |
| `crates/dz_project/src/std/` | the float implementations of `Ord` |
