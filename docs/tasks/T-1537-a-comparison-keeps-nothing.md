---
id: T-1537
title: A comparison keeps nothing of what it compares
milestone: M12
status: done
kind: bug
area: placement
filed: 2026-12-28
---

`lent.pop() == none`, where `lent` holds views of a `String`, put that `String` on the heap: the check of the regions took a comparison
for a use that could keep its operands, where the one that proposes the places did not. What a comparison compares is read and dropped,
so neither says so now. The homes walk already knew (T-0997).

Found by `the_region_check_refuses_nothing_the_proposer_places_in_the_corpus` on `tests/run/casts_through_references`. No other program
of the corpus changes a place, and none of the benchmarks.

## Where the code is

| What | Where |
|---|---|
| The rule | `ExprKind::Binary`, `crates/dz_flow/src/ties/body/exprs.rs` |
