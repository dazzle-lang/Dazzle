---
id: T-1221
title: A base's arguments and a parameter's default are read by no ownership check, nor moved out of what they take
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-24
---

**Critical.** Found by the audit of ownership and memory of 2026-12-24 (MO-01, MO-07). A body starts in more
places than its block, and each walk of it began at the block alone:

- `pub Whole(l: Loud) : Base(l)` wrote no move of `l`, so the base kept it and the end of the constructor
  dropped it: used after it was freed, and dropped twice. `: Base(s) { again = s }` was accepted.
- The block a parameter's default is, `n: usize = { let a = make(); let b = a; let c = a; … }`, moved
  nothing and was checked for nothing: moved twice, a view read after its list was cleared.
- `#[no_heap]` did not see what a base's arguments allocate, and placement had no entry for them.

**Done** (2026-12-25): `Body::roots` names every place a walk starts from (the block, `: Base(…)`, each
parameter's default, closures, lifted values), and its pattern names every field of `Body`, so a new field
does not compile until it is said whether it is one. The moves, the drops, the ties, `#[no_heap]` and the
placement go over it. A default is checked as a body that hands its value back, as a field's is.

What a base's arguments make is placed: with the value being built where the constructor is told where that
is, on the heap otherwise. The body's own region is no choice, since it opens after them. No line of the
corpus' `what_the_corpus_sends_out_of_a_region_is_pinned` moved; the lines added are the new program's.

Tests, each seen to fail before: `every_root_of_a_body_is_checked` (`dz_flow/tests/flow.rs`), five mistakes and
a program with none in every kind of root; `tests/errors/base_arguments_and_defaults_followed.dz` and
`no_heap_base_arguments.dz` (both were accepted); `tests/run/base_arguments`, which crashed.

Not this: views given to a base's constructor are T-1231.

## Where the code is

| What | Where |
|---|---|
| the roots | `crates/dz_hir/src/lib.rs`, `BodyRoot`, `Body::roots` |
| the moves | `crates/dz_check/src/moves.rs`, `insert` |
| use after move, drops, ties | `crates/dz_flow/src/lib.rs`, `check_body`, `check_own`, `Flow::body` |
| what the base keeps, in ties and regions | `crates/dz_flow/src/ties/body/regions.rs`, `base_init` |
| placement | `crates/dz_flow/src/placement.rs` (`Up::BaseInit`), `placement/propose.rs`, `placement/escapes.rs` |
| `#[no_heap]` | `crates/dz_flow/src/no_heap.rs`, `facts` |
