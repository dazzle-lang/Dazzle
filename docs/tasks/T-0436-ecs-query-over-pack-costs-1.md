---
id: T-0436
title: The ECS query over a pack costs 1.35x the time of the query2 it replaced
milestone: M15
status: open
kind: feature
area: codegen
---

**Found by T-0301 on 2026-12-06.** The ECS battle moved from `query2<A, B>` to the one query
over a pack, `world.query<&Position, &Team>()`. Same checksums, but 1.35x the time: clang
119 ms against 163 ms, gcc 106 ms against 140 ms (`battle 600 100`, `-ffp-contract=off`,
best of 5, interleaved). The C++ and Rust halves still have a hand-written two-component
query, so `RESULTS.md`'s ecs row moved from 0.65x / 0.87x of C++ toward about 0.88x / 1.14x.
The user chose to keep the general query and win the time back here.

**What is left, from `perf` and the disassembly of `battle__fight`** (everything inlines;
only `Query::start` stays a call):

- The query is a struct in memory (`it_5`), and its rows, its entity and each pool's `row`
  are stored back to the stack every row; `query2`'s live in registers.
- Each `Read`/`Write` has a `walks: bool`, set once in `start` (`Fetch::mark`). Neither
  compiler unswitches the loop on it, so every row tests both pools' flags and picks the
  entity with a `cmov` chain (`entity_of`).
- `query2` read the walked storage's entity and probed the other's sparse array, and nothing
  else.

**Ways in, to try and measure** (against `query2`'s code, which is in git before T-0301):

- In the library: a walked storage known from the types rather than a flag. E.g. a `start`
  that reorders nothing but hands `seek` the walked pool's entity slice once, so the loop
  reads `entities[row]` with no test.
- In `dz_c`: keep a `for` loop's iterator in locals (scalar replacement the C compiler can
  see), which would help every iterator, not only this one.

Done when the battle on the general query is within a few percent of `query2`'s time on
both compilers, and `RESULTS.md` is re-run.

## Where the code is

| Piece | Location |
|---|---|
| The query | `tests/bench_programs/ecs/libs/ecs/src/query.dz`: `Fetch`, `Read`, `Write`, `Query::seek` |
| `World::query` | `tests/bench_programs/ecs/libs/ecs/src/world.dz` |
| How a `for` over an iterator is lowered | `crates/dz_c/src/` (the `for` statement's emission) |
| Timing | `python3 tools/bench_programs.py` (see `tests/bench_programs/README.md`) |
