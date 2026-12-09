---
id: T-0519
title: The ECS example's query looks each pool up once per row, as the benchmark's does
milestone: M15
status: done
kind: feature
area: examples
---

**Found on 2026-12-09**, by a generic ECS written in Dazzle, Odin, Goose and Valk outside
this repository. Its first Dazzle query was modelled on `examples/ecs`, and ran 1.37x the
time of the fixed one (0.273 s against 0.200 s, same checksum).

`examples/ecs/src/query.dz` tested each row with `every(..pools.contains(entity))`, then
fetched each value again by entity in `get`, `..pools.fetch(entity)`. So a query of three
components made six sparse lookups for each entity it found, the walked pool's two
included, where a hand-written query makes two: one for each pool not walked, which both
tests and fetches. `current()` also asked every pool for the entity at `row` again, in
`seek` and in `get`. T-0436 fixed this in the benchmark's copy,
`tests/bench_programs/ecs/libs/ecs/src/query.dz`, on 2026-12-06; the example kept the old
shape, and an example is what a reader copies.

The example now has the benchmark's design: each pool keeps the row its `find` found, which
`fetch` reads; the walked pool, chosen once in `start` by `mark`, answers from the row the
query is at with no lookup; and the query loops over the walked pool's entities, a slice
found once. It keeps the example's plainer style: no `#[inline]`, and no `entity` field,
since `get` reads `walked[row]`. The output and the three tests are unchanged.

Why each pool holds its row, not the loop: a pack holds no local per element, so a row
found in `seek` cannot be kept for `get` except in the pool. T-0520 proposes letting it.

## Where the code is

| Piece | Location |
|---|---|
| The query | `examples/ecs/src/query.dz`: `Fetch`, `Read`, `Write`, `Query::start`, `Query::seek` |
| What it reads of a pool | `examples/ecs/src/sparse_set.dz`: `entities`, `value`, `value_mut`, `row_of` |
| `World::query` | `examples/ecs/src/main.dz` |
| The design it copies | `tests/bench_programs/ecs/libs/ecs/src/query.dz` (T-0436) |
