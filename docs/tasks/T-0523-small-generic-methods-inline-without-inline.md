---
id: T-0523
title: "Small generic methods inline without #[inline]: a query took 1.27x the time until each was marked"
milestone: M15
status: open
kind: feature
area: codegen
---

**Found on 2026-12-09** by the ECS of T-0525. The user asked for it ("automatic inline is a
cool task to do").

## What was measured

A generic ECS library whose query and storage methods are one-liners (`len`, `owner`,
`row_of`, `value`, `find`, `fetch`, and the query's `valid`, `get`, `advance`, `seek`). Its
physics system runs four queries over 55,000 entities, writing in place. Time over 200
frames, clang, Windows, two runs each:

| Build | physics |
|---|---|
| `--release` | 49-51 ms |
| `--shipping` | 42-43 ms |
| `--release`, every method of the query and the storage marked `#[inline]` | 38-39 ms |
| Goose, the same system written in Goose | 45-50 ms |

So a release build pays 1.27x for not writing `#[inline]` on functions a C compiler would
inline on sight, and a shipping build still 1.1x. The benchmark's own ECS library
(`tests/bench_programs/ecs/libs/ecs`) marks every such method, which is why the benchmarks
never showed it; `examples/ecs` marks none, and neither would a user.

## Why

A generic function's instance is written to its module's `.inst.c`. A release build leaves it
there and relies on ThinLTO to inline it into the files that call it: `copied_body` in
`crates/dz_c/src/lib.rs` keeps instances out of each file so an edit rebuilds less, which
its comment measured at 1-3% on the benchmarks (T-0214 made `#[inline]` reach other
modules' instances). Probably, not yet checked in the assembly: ThinLTO's cross-module
inlining is more conservative than a C compiler's within one file, and a query's methods are
called through several layers (`Iterate::get` calls `Fetch::fetch` calls `Storage::value`),
so the loop keeps calls. A shipping build copies
instances into each file that calls them (`copy_instances`), which recovers half. `#[inline]`
makes each a forced `static inline` copy in an optimised build (`FnPiece::inline` 2), which
recovers it all.

## What to do

- Decide which functions `dz` should treat as `#[inline]` without being told: say, a body
  with no loop and at most a few statements, or one that only reads a field, indexes, or
  calls another such function. Copy them `static inline` into each calling file in an
  optimised build, as the per-type helpers already are (`pieces.rs`, "small function every
  file may call").
- Measure the rebuild time it costs: instances stay out of each file for an edit's rebuild
  (0.82 s against 0.42 s for `ecs`, `copied_body`'s comment); copying only small ones may
  keep most of that.
- Measure the benchmark programs with the library's `#[inline]`s removed, the run that would
  have caught this, and keep one such program in the suite (T-0524 is the ECS shape).
- `#[inline]` stays for what the rule does not reach; spec §12.8 would say what is inlined
  unasked if the rule is visible to users.

## Where the code is

| Piece | Location |
|---|---|
| Which bodies an optimised build copies into callers | `crates/dz_c/src/lib.rs`: `copied_body`, the `inline_names` and `forced_*` sets, the copy at `self.optimized && copied_body(...)` |
| How a function's piece says it is copied, and forced | `crates/dz_c/src/pieces.rs`: `FnPiece::inline` |
| Per-type helpers already copied `static inline` | `crates/dz_c/src/pieces.rs`, where `decls` are gathered |
| The build modes and their LTO | `crates/dz/src/toolchain.rs` (`THIN_LTO`, `-flto=auto`); spec §16 |
| `#[inline]` | spec §12.8, attributes |
| A library that marks everything, and one that marks nothing | `tests/bench_programs/ecs/libs/ecs/src/query.dz`; `examples/ecs/src/query.dz` |
