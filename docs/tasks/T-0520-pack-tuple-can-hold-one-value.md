---
id: T-0520
title: A pack's tuple can hold one value per element and be read beside the pack
milestone: M12
status: done
kind: feature
area: language
---

**Done 2026-12-10, r249.** Proposed 2026-12-09; the user settled the design on 2026-12-10, in
"Settled so far" below, which overrides the sketch and the questions above it. Built as
settled: `(..R per P)`, patterns over several tuples of one pack (two packs are DZ0903),
`or` with a value or a way out in a pattern, `..x or y` read as `..(x or y)`, and `xs: ..R`
pack parameters. Building it found a leak, now fixed: a value made for an argument list or a
tuple was not dropped when a later entry left by `or return`. The three ECS queries now keep
their rows in `(..usize per A)`: 10% fewer instructions with gcc on `ecs` and `ecs_frames`,
3% with clang, the same checksums.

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

## Settled so far (2026-12-10, the user's answers)

- **Add it.** The user likes the idea; the syntax was the open part.
- **The spelling is `(..R per P)`**: `R` once for each type of the pack `P`, where `R` need
  not name `P`. `rows: (..usize per A)`. `per` is a word only in this position.
- **A pattern walks two or more tuples in step only when they are of the same pack**, so
  their length is one and checked once, generically. A tuple of another pack in the same
  pattern is an error at the pattern.
- **One pack is enough.** The sketch above split the walked storage out as `A`; the user
  asked whether `per` removes the need, and it does: `examples/ecs` already walks the
  shortest of one pack chosen at run time, and with `per` the query keeps `walks: (..bool
  per A)` and `rows: (..usize per A)` itself, so `Read` and `Write` go back to plain
  references. The walked pool's row is `row` itself, through a helper the pattern calls
  (`row_in(pool, walks, e, at)`), since a pattern holds no branch.
- **`or` may stand in a pattern**, the user's choice over a std `all` with the rule kept.
  After it, a value (`..xs or 0`) or a way out (`or return`, `or break`, `or continue`,
  `or unreachable`, `or panic`), checked once against the pack's types; `or { … }` stays out,
  as every block does. Elements run in the pack's order, so a way out leaves after the
  earlier ones ran: the spec says so. This also lets a pattern call a fallible function,
  `(..A::open(world) or return,)`, which today it cannot. The query's seek then stops at the
  first pool without the entity:

  ```dz
  fn found(&mut self) -> bool {
      let e = walked[row]
      rows = (..row_in(pools, walks, e, row) or return false,)   // rows unchanged on a miss
      return true
  }
  ```

  The work is in `dz_flow`: moves, ties and definite return read a pattern (`Expand`) as
  straight-line code, and must learn it can leave after some elements ran and moved. An
  element built before the exit is dropped, as `f(a(), b() or return)` drops `a()`'s.
- **A pack parameter may be `..R` where `R` names the pack**, `fn all<..T>(xs: ..T?)`, as a
  tuple type already may (`(..T?)`). Today it is DZ0902. Each argument is one `R`: `all(a,
  b)` with `a: i32?`, `b: f64?` makes `T` the pack `i32, f64`. With it a call takes a pattern
  with no tuple around it, `all(..row_in(pools, walks, e, row))`, so no `(..e,)` comma; the
  comma rule of D-0124 stays for a tuple literal.
- **Which pool is walked stays a run-time choice**: the shortest, as `examples/ecs` does
  now, so `query<Transform, Render, Player>` walks `Player` when it holds the fewest, in any
  order the types are written. The `walks` tuple keeps the choice.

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
| `per`: parsed, printed, lowered | `crates/dz_parse/src/ty.rs`, `TypeKind::Expand`'s second field; `crates/dz_check/src/lib.rs`, `lower_expansion` |
| Several tuples in a pattern; two packs refused | `packs.rs`: `pack_tuples_in`, `expansion`, `refuse_mixed_packs`; `hir::ExprKind::Expand`'s `over` and `elem` lists |
| `or` in a pattern | `packs.rs`, `copyable_node`; `dz_hir`'s `remap_children` and `is_jump`; the parser's prefix `..` in `crates/dz_parse/src/expr.rs` |
| Drops on a way out of a list | `crates/dz_c/src/lower.rs`, `args_in_order`, `made_fresh` |
| Tests | `tests/run/pack_rows`; typed.dz's `RowQuery`; errors.dz's `per_no_pack`, `TwoPacks`, `pattern_or_block` |
| The two queries fixed by hand | `tests/bench_programs/ecs/libs/ecs/src/query.dz` (T-0436), `examples/ecs/src/query.dz` |
