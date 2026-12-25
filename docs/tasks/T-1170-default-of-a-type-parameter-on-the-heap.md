---
id: T-1170
title: The default of a type parameter, `let x: T`, goes on the heap, and `#[no_heap]` refuses it
milestone: M22
status: open
kind: bug
area: placement
filed: 2026-12-25
---

`fn churn<T>() { let x: T }`, called as `churn<P>()` with a plain `struct P { pub n: i32 = 0 }`:

- `dz placements --heap` says `T{…}  heap: a copy the check does not follow`, though a `P` has no memory of its own;
- marked `#[no_heap]`, it is refused (`DZ0437`) for the same reason, at any `T`, an `i32` too.

What `T` allocates in its default is then on the heap, where a `let x: P` puts it in the scope's region. It is safe and slower.
`let x: [1]T` and `let x: Held<T>` are right. Found while writing T-1160's test, whose program uses `[1]T` for that reason: the
placement tests hold that the check refuses nothing the proposer places.

## Where the code is

| What | Where |
|---|---|
| the site the check never sees | the last loop of `analyse_regions` in `crates/dz_flow/src/ties/body.rs`: `copy && !regions.seen.contains(&i)` |
| what makes it a site | the default of a type parameter, `default_of` in `crates/dz_flow/src/implicit.rs` |
| the test that holds it | `the_region_check_refuses_nothing_the_proposer_places_in_the_corpus`, `crates/dz_flow/tests/placement.rs` |

A change to placement is measured with `tools/bench_ab.py` before it is committed.
