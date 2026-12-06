---
id: T-0436
title: The ECS query over a pack costs 1.35x the time of the query2 it replaced
milestone: M15
status: done
kind: feature
area: codegen
---

**Found by T-0301 on 2026-12-06.** The ECS battle moved from `query2<A, B>` to the one query
over a pack, `world.query<&Position, &Team>()`. Same checksums, but 1.35x the time: clang
119 ms against 163 ms, gcc 106 ms against 140 ms (`battle 600 100`, `-ffp-contract=off`,
best of 5, interleaved). The C++ and Rust halves still have a hand-written two-component
query, so `RESULTS.md`'s ecs row would have moved from 0.65x / 0.87x of C++ toward about
0.88x / 1.14x. The user asked for the time back, the same day.

## What it was (2026-12-06)

**Measured first, as the benchmark builds it.** The comparison above was of binaries built
without the benchmark's 64-byte alignment of functions and loops (T-0346). Built aligned,
part of clang's gap was where the loop landed. What `perf stat` showed: the pack query ran
1.49x `query2`'s instructions, with the same cache misses and no branch misses, so it was
work, not stalls.

**The work was a choice made once and tested every row.** Each storage of a query had a
`walks` flag, set when the query starts, and every row read the entity through every
storage's flag and probed each according to it. `query2` had the same choice,
`scan_first`, but tested it outside its loop, by hand. Neither compiler took the test out
of the pack query's loop. With the walked storage fixed in the generated C by hand, gcc ran
the battle in 0.78x `query2`'s time.

**What changed:**

- The query keeps the walked storage's entities, `walked: &[]Entity`, found once in
  `start`, and reads `walked[row]`; it loops to `walked.len()`, not to a copy of the length,
  so the C compiler drops the check of `walked[row]`. That needed a constant empty slice to
  start from, which the compiler could not build: T-0438.
- gcc gets `-funswitch-loops` in an optimised build, beside its two inlining params
  (T-0190, T-0234). GCC unswitches only at `-O3`, clang at `-O2`. With it the battle went
  from 150 to 103 ms with gcc and no other benchmark program moved by 1%, every checksum
  the same.

**Where it is now**, against `query2` as built before T-0301 (best of 7, aligned): gcc
0.97x and 0.98x, clang 1.03x and 1.02x (`600 100` and `3000 30`). What is left on clang,
2-3%, is the checked read of `walked[row]`: with the entities read through a raw pointer
inside `unsafe` it was level, and the library keeps the check.

## Where the code is

| Piece | Location |
|---|---|
| The query | `tests/bench_programs/ecs/libs/ecs/src/query.dz`: `Fetch`, `Read`, `Write`, `Query::start`, `Query::seek` |
| `World::query` | `tests/bench_programs/ecs/libs/ecs/src/world.dz` |
| gcc's flags in an optimised build | `crates/dz/src/cbuild.rs` (the `opt` flags: `--param`s, `-funswitch-loops`) |
| What the report says the flags are | `tools/bench_programs.py` (`report`) |
| Timing | `python3 tools/bench_programs.py` (see `tests/bench_programs/README.md`) |
