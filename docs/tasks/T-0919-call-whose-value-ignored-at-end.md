---
id: T-0919
title: A call whose value is ignored, at the end of a function that returns nothing, goes to the heap
milestone: M5
status: done
kind: bug
area: memory
filed: 2026-12-22
---

Found while checking T-0873's ledger against the placement test. In

```dazzle
fn last() {
    mk()
}
```

`mk`'s value is dropped where the call ends, so it could be made in `last`'s region, as it is
when a statement follows it. The region check takes the last expression of a function's block for
the value the function returns, even when the function returns nothing, and sends it to the heap:
`dz placements` says "heap: outlives `last`". The program is right, and spends one allocation
more than it has to.

## What to do

Where the check follows a body's last expression as returned, leave out a body whose return type
is `void`. Then take `drop_ledger` out of the reason in `CHECK_REFUSES`
(`crates/dz_flow/tests/placement.rs`); it stays in the list for `t_c_list_swap`, which is the
same case as `taken_from_regions`. A change to placement is measured: `python3 tools/bench_ab.py`.

## Where the code is

- `crates/dz_flow/src/ties/body.rs`: where a value is recorded as returned, "The value is returned"
- `crates/dz_flow/src/placement.rs`: the region check, "Step 2"; the reason's text, `Refusal::Outlives`

## Done (2026-12-23)

The walk of a block took its last expression for what the block hands on, wanted or not. One that
nothing takes gives nothing now, in a function that returns nothing, an `if` or a loop's body
(`block_scope`, `crates/dz_flow/src/ties/body.rs`): `mk()` goes in the block's own region.
`drop_ledger` stays in `CHECK_REFUSES` for `t_c_list_swap`.

**Measured** on Windows: the C of all 19 bench programs is the same before and after, so there was
nothing to time. In the pinned snapshot, the ledger's ignored calls left the heap.
Test: `an_ignored_last_call_stays_in_its_block` in `crates/dz_flow/tests/placement.rs`.
