---
id: T-0484
title: A release build's link is 45 ms slower since 0.4
milestone: M22
status: open
kind: bug
area: build
---

The whole suite run at `master` on 2026-12-08 (eff9d9e9, recorded in
`tests/bench_programs/history.jsonl` and `latest.json`) builds the small programs from clean
40 to 65 ms slower than 0.4's run the same morning on the same machine (`v0.4.0`, the
website's 0.4 point), with clang and g++ alike, while the C++ halves build in the same time.
Every phase `dz build --timings` reports is the same but one: **the link**, `nbody` 0.151 →
0.192 s and `frame` 0.169 → 0.214 s with clang. Run time is better in the same run (`json`
0.65 → 0.60 of the C++ half's, `expr` 0.80 → 0.74).

A release build links with link-time optimisation, which compiles the standard library and
the runtime again at the link, so what grew is likely what every program links: the region
stack's code since 0.4 (`std/memory/scope_pool.dz` and `scope_arena.dz`, T-0476 to T-0482;
the runtime's pages natives and kept reservations, `crates/dz_c/src/runtime.rs`), or another
change since the tag (14 commits touch those files). A fixed 45 ms on every program, small
or large, points at code linked whether used or not, or at something the link now does once
(a new system library, a thread-local destructor's registration).

To do:

- Find which commit since `v0.4.0` moved it: time `dz build --release` from clean of `nbody`
  (`--timings`, the link phase) at the tag, at T-0476's merge, and at `master`; bisect
  between the two that differ.
- Look at what the link compiles: the size of the LTO objects of `std` and the runtime at
  each, and `-ftime-report` (clang) or `-ftime-report` with `-flto` (gcc) on the link.
- Bring it back if the cause allows (code that need not be linked into a program that does
  not use it, or `noinline` on a cold path LTO now inlines everywhere), and measure the run
  time it costs if anything; record a run with `tools/bench_programs.py --record` after, so
  the website's point shows it.

## Where the code is

| What | Where |
|---|---|
| The two runs to compare | the website's `src/data/benchmarks/2026-12-08-7956ebc.json` (0.4) and `tests/bench_programs/latest.json` (eff9d9e9) |
| The link and its flags | `crates/dz/src/` (`dz build`, `--timings`); `tools/bench_programs.py` (`MODES`, `ALIGN_FLAGS`) |
| What grew since 0.4 | `crates/dz_project/src/std/memory/`, `crates/dz_c/src/runtime.rs` |
