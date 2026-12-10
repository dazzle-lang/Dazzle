---
id: T-0523
title: "Small generic methods inline without #[inline]: a query took 1.27x the time until each was marked"
milestone: M15
status: done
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

## What was done (2026-12-09)

An optimised build copies every small function or method, one of fewer than 40 expressions
as written, `inline` into each file that calls it, generic or not, except `std`'s own
functions that are not generic (`copied_body`, `Gen::small_spans`, `lower::small_body`,
which the profiler's "untimed" rule shares). The C compiler decides whether to inline;
nothing is forced, and `#[inline]` still forces. Linux, i5-13500, `tests/bench_programs/ecs`
with its 31 `#[inline]`s removed, against the same program marked:

| Build | clang | gcc |
|---|---|---|
| `master` | 1.59x | 1.41x |
| small generic instances copied, nothing else | 1.02x | 1.33x |
| small bodies copied, `std`'s non-generic ones left | 1.06x | 1.10x |

What decided the shape:

- **Written size, not instance size.** `seek` is 29 expressions written and 45 in an
  instance whose pack is expanded; counted per instance it was left out, and nothing changed.
- **Not only generic instances.** gcc's half of the gain is `every`, `any`, `shortest` and
  `longest`: their pack is of values, so each is one plain function in `ecs.c`.
- **Not `std`'s plain functions.** Copying every small body made `game_frames` 1.04-1.06x
  slower: `i32`'s `Format::format`, for the `format!` of a unit's death, was inlined into
  `collide`, whose loop then ran 9% more instructions (found by halving the set copied).
  `std` marks its hot small functions by hand; the rest is mostly what a program does once in
  a while. Left out, `game_frames` is level.
- **No size limit without loops.** Bodies of up to 24 expressions with no loop gained nothing:
  `seek` has the loop that matters.

The suite against `master`, clang, 5 runs: every program 0.97-1.04x, `roguelike_frames`
0.97x. Rebuild after a one-line edit is level but for `ecs`, 0.59 to 0.89 s, whose program
file now holds the library's small methods. **Measured again 2026-12-10** (clang, release, `ecs`, each
commit's own programs, 5 builds): it is the build from clean that grew, the C compile 515 to
747 ms (0.64 to 0.89 s in all), and the rebuild after a one-line edit that fell, 438 to 54 ms
of C compile, at 03e7d76a against 44bf43b5. Keeping a program without `#[inline]` in the
suite is T-0524's.

## Where the code is

| Piece | Location |
|---|---|
| Which bodies an optimised build copies into callers | `crates/dz_c/src/lib.rs`: `copied_body`, `Gen::small_spans`, the `inline_names` and `forced_*` sets, the copy at `self.optimized && copied_body(...)` in `Gen::function` |
| What "small" is | `crates/dz_c/src/lower.rs`: `small_body` |
| How a function's piece says it is copied, and forced | `crates/dz_c/src/pieces.rs`: `FnPiece::inline` |
| Per-type helpers already copied `static inline` | `crates/dz_c/src/pieces.rs`, where `decls` are gathered |
| The build modes and their LTO | `crates/dz/src/toolchain.rs` (`THIN_LTO`, `-flto=auto`); spec §16 |
| `#[inline]` | spec §12.8, attributes |
| A library that marks everything, and one that marks nothing | `tests/bench_programs/ecs/libs/ecs/src/query.dz`; `examples/ecs/src/query.dz` |
