---
id: T-0301
title: Port the ECS benchmark's library from query2 to the one query over a pack
milestone: M19
status: done
kind: feature
area: concurrency
---

**Asked for by the user on 2026-11-29**, after seeing the benchmark still call
`world.query2`: not needed now.

**What is there.** `tests/bench_programs/ecs` has its own library, written before type
parameter packs (T-0172): `query<A>()` and `query2<A, B>()`, both handing out `&mut`, with
every component behind one tie, `@components`. The single `query<view ..A: Access>`
([T-0282](T-0282-query-keyed-by-type-where-query.md), D-0124) went only into `examples/ecs`.
Neither is in `std`.

**Why it matters.** With a tie per component type, two systems on different components may
run side by side in a `parallel` block, which M19's criterion (§19) asks of "a program on the
same library" as the one whose loops are split.

**What it does not do by itself.** `query` takes `&mut self` even for `&T`, so a pass of a
`parallel for` still cannot ask the world for one (DZ0430), as `separate` and `fight` do
today ([T-0295](T-0295-ecs-battle-separate-fight-write-other.md)). Whether a query made
before the loop can be walked inside each pass is untried.

**To find out on the way.** `examples/ecs`'s query has no `ParallelIterate`. The bench's
`query2` was tuned for speed (T-0240), and the benchmark compares with C++ and Rust, so
measure the general query against it before keeping it.

## What was done (2026-12-06)

The bench library has one query, `world.query<&Position, &mut Velocity>()`, as
`examples/ecs`'s, and the world a tie per component type, `tie @[T] = m_storages[T]`;
`query`, `query2` and their `ParallelIterate`s are gone (nothing walks a query in a
`parallel for`: T-0295's mode splits lists made before the loop). `storage<T>` and
`resource<T>` are `in self@[Storage<T>]`. `tests/run/ecs_side_by_side` is the criterion's
program: two systems in a `parallel` block, one writing `Position`, one `Health`, both
reading `Velocity`, clean under ThreadSanitizer with clang and gcc.

**Measured against `query2`**, the user's condition for keeping it: same checksums, and 1.35x
the time (`battle 600 100`: clang 119 against 163 ms, gcc 106 against 140). It was 7.8x at
first with clang: `Fetch::entity_if` returned an `Entity?`, and the optional's layout cost a
stalled load a row (T-0437), so it answers a sentinel, `NOBODY`. Then the walked storage
was found once, in `start` (`Fetch::mark`), not by comparing lengths every row, and it is
not probed. What is left is the query's state kept in memory and a flag tested per row, which
the user chose to leave to a codegen task, T-0436, keeping the general query. T-0436 won it
back the same day: level with `query2` on both compilers.

## Where the code is

| Piece | Location |
|---|---|
| The bench's library | `tests/bench_programs/ecs/libs/ecs/src/` (`world.dz`: `query`, `query2`; `query.dz`, with both `ParallelIterate`s) |
| The query over a pack | `examples/ecs/src/query.dz`; `World::query` and its ties in `examples/ecs/src/main.dz` |
| Its callers | `tests/bench_programs/ecs/src/main.dz` |
