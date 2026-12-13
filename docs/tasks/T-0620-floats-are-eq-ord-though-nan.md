---
id: T-0620
title: Floats are Eq and Ord though NaN breaks both, as it breaks Hash
milestone: none
status: done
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

**Decided, 2026-12-13, by the user: floats keep `Eq` and `Ord`, and a float's `cmp` puts
NaN last.** Every NaN sorts after every number and compares equal to every other NaN, and
`-0.0` equals `0.0`, so `cmp` agrees with `<` and `==` everywhere but on NaN; the operators
stay the machine's IEEE ones. That is simpler than totalOrder, which would also have put
`-0.0` before `0.0` against `==`. `sort`, `max`, `BinaryHeap` and every `T: Ord` body then
get a well-defined order whatever they hold. The cost is one NaN test, only when two values
compare equal. The user's question on the way: floats were never taken out of `Eq` and
`Ord` (r11 gave every number both); it is `Hash` they never had (r45). §11.2 says how a
float's `cmp` and `==` differ.

**Built, 2026-12-13 (r270):** `eq` agrees with `cmp`, NaN equal to NaN, since `Ord : Eq`
and a `T: Eq` body must find a NaN it was given; the decision named `cmp`, and an `eq` that
disagreed with it would leave the hole open in `contains` and every other `T: Eq` body. The
operators, `==` included, stay IEEE's.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `docs/spec/11-operators.md`, §11.2 | the rule |
| `docs/spec/14-memory-and-allocators.md`, §14.2 | why floats are not `Hash` |
| `crates/dz_c/src/lower.rs`, `primitive_trait_call` | a float's `cmp` and `eq`, as calls to the two below |
| `crates/dz_c/src/runtime.rs`, `dz_float_cmp`, `dz_float_eq` | NaN last, and equal to NaN |
| `crates/dz_check/src/check.rs`, `comparison_through_trait` | `<` on a `T: Ord` is a `cmp` |
| `tests/run/float_order` | sort, heap, `T: Ord` and `T: Eq` bodies, beside the operators |
