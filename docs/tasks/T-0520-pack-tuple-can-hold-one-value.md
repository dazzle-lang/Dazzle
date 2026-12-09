---
id: T-0520
title: A pack's tuple can hold one value per element and be read beside the pack
milestone: none
status: open
kind: design
area: language
---

**A proposal, for the user to decide (2026-12-09); nothing is built.** The user asked for it
to be written down and tackled later.

## The problem

The plain way to write a query over a pack of storages is slow, and the fast way needs the
storages restructured by hand. A query has to find each entity's row in every storage it
does not walk, test that all were found, and then read the values at those rows. With a
fixed number of components that is one lookup per storage, its row kept in a local:

```dz
let rb = b.row_of(e) or continue
let rc = c.row_of(e) or continue
use(a.value(row), b.value(rb), c.value(rc))
```

Over a pack, the rows cannot be kept, so the natural code tests every storage and then looks
each up again to fetch, `every(..pools.contains(e))` and then `..pools.fetch(e)`: twice the
lookups. The ECS benchmark's query paid 1.35x for it until T-0436, and an ECS written
outside this repository the same way 1.37x; `examples/ecs` had the slow shape until it was
fixed by hand too. Both fixes give each storage's wrapper a `row` field that `find` sets and
`fetch` reads, plus a `walks` flag, `mark` and `entities_if` to single out the walked
storage. That is state that belongs to the loop, moved into the storages because the
language gives the loop nowhere to keep it.

## What the compiler accepts today (r235)

Probed with a two-element pack of a trait `Pool { fn row_of(&self, e) -> usize?; fn at(&self,
row) -> i64 }`:

| Written | Today |
|---|---|
| `let rows = (..pools.row_of(e),)`, a local | accepted, typed `(..usize?)` |
| a field `rows: (..usize?)` in `struct Q<..A: Pool>` | DZ0902: `usize?` names no pack, so `..usize?` is not a type |
| `total(..pools.at(rows))`, the pools and the rows in step | DZ0505: the pattern is not read as one, `(..A)` has no field `at` |
| `found(..rows)` into a variadic slice `..usize?` | DZ0554: only a slice is spread into a variadic slice |
| `rows.0` | DZ0902: a pack's element has no position, by §8.7's design |

So a tuple with one value per element can be made, but it cannot be stored in a field, and
nothing can read it element by element beside the pack it came from. The last row is the
spec's rule and not part of the proposal.

## What would make the plain query the fast one

Two additions to §8.7, each needed for a query that keeps its rows between `seek` and
`get`; syntax is placeholder:

1. **A type repeated once per element of a pack it does not name**: `(..usize? for A)` (or
   some spelling) is a tuple with one `usize?` for each type of `A`, usable as a field's
   type, as the local above is already inferred to be.
2. **A pattern over two or more tuples of the same pack, in step**: `..pools.at(rows)`, where
   `pools: (..A)` and `rows: (..usize? for A)`, calls `at` on each storage with its own
   row. Both tuples are walked by the same pack, so they always have the same length; the
   pattern is still checked once and compiled once per element.

With them the query keeps its rows itself:

```dz
view struct Query<view A: Access, view ..B: Access> {
    walked: A::Pool
    others: (..B::Pool)
    rows:   (..usize for B)
    row:    usize = 0

    fn seek(&mut self) {
        while row < walked.len() {
            let found = (..others.row_of(walked.owner(row)),)
            if every(..found != none) {
                rows = (..found or unreachable,)   // one more gap: `or` in a pattern
                return
            }
            row += 1
        }
    }
}
// get: (walked.owner(row), walked.value(row), ..others.value(rows))
```

The sketch shows a third gap the design should settle: `or` may not stand in a pattern
(§8.7 sends it to a helper function), so turning `(..usize?)` into `(..usize)` needs a
helper per use, or the rule relaxed.

## Questions for the user

- Whether to add this at all, or keep the wrappers' state as the idiom and document it in
  §8.7 as how a pack keeps per-element state.
- The spelling of a repeated type that names no pack.
- Whether a pattern may name several tuples of one pack, and whether they must be of the
  same pack or merely the same length.
- Whether `or` (and `!=` against `none`) may stand in a pattern.

## Where the code is

| Piece | Location |
|---|---|
| The rules today | spec §8.7, `docs/spec/08-generics.md`; D-0121, D-0124 |
| A repeated type: the DZ0902 for `..usize?` | `crates/dz_check/src/lib.rs`, `lower_expansion` |
| Patterns over a pack's tuple: which tuple a pattern walks, its type, its expansion | `crates/dz_check/src/check/packs.rs`: `check_pattern`, `pattern_over`, `pattern_ty`, `expand_node`; then `hir::ExprKind::Expand`, copied per element by `dz_mono` |
| A pack's element named by position (DZ0902) | `crates/dz_check/src/check.rs`, the tuple field access |
| The two queries fixed by hand | `tests/bench_programs/ecs/libs/ecs/src/query.dz` (T-0436), `examples/ecs/src/query.dz` |
