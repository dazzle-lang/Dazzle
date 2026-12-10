---
id: T-0554
title: "Review the allocator's thresholds: which test or benchmark holds each"
milestone: M22
status: done
kind: feature
area: memory
---

**Done on 2026-12-10**, the user's ask after a week of memory fixes that each turned up
another: each threshold of the region allocator was tuned to one program, and the next
problem was often two of them meeting (T-0547 was T-0522's search meeting the C compiler's
inlining; T-0551 was T-0522's slots meeting T-0476's huge-page rule).

## How

Each of 24 thresholds was changed in turn, to about a quarter and four times its value or
to "off", in a worktree of its own (`target/mutate/`), and the eighteen memory programs of
`tests/run` run against their `expected.txt`: 54 changes. The ones no test noticed were then
run through `tools/bench_ab.py` against HEAD, five runs a side, the bench suite and
`ecs_frames`' five forms. The result is section 12 of `docs/memory.md`.

## What it found

- 49 of the 54 changes failed no test. Only `region_stack` noticed any, and those five only
  at an extreme.
- **One test had been vacuous since 2026-12-09.** `region_stack`'s "two recurring sites in one
  slot keep it" needs `frame_a` and the second site to hash to one slot of the 512-slot site
  table, and a site's key is its line and column. T-0495 added lines above them a day after
  T-0490 wrote the test. The line printed `true` with `SCOPE_SITE_PROBES` at 1. The second site is now
  `second_frame_sharing_a_slot`, one line lower, which shares `frame_a`'s slot again, and
  `dz_c`'s new `region_sites` test fails, saying how to fix it, when they part. With one probe
  the line now prints `false` (the sites end 64 MiB below their peak).
- Five thresholds are held only by the benchmarks. `SCOPE_SLOTS` at 8 put `ecs_frames fresh
  alone` at 45 MiB, not 10. `SCOPE_SPARE_UP` at 0 gave `words` 1.4 MiB more. `SCOPE_LARGE` set
  to never gave `words` 1.2 MiB more. The two 4 MiB small-page prefixes add 1.5 to 4 MiB to
  every small program on Linux when removed.
- Seven matter only on Windows or on paths the suite does not take: added to T-0480.
- Two are cliffs: T-0555. Three rules are unnamed numbers, and the 4 MiB is written twice:
  T-0556.
- `expr` and `parse_then_build` land 0.8 MiB apart from run to run, so the gate marked them in
  eighteen runs of nineteen; it now marks memory past half a MiB and 2%.

The gate also runs `ecs_frames`' forms now: its default form, lent to threads, showed
neither T-0522's nor T-0551's cost.

## Where the code is

| Piece | Location |
|---|---|
| The review | `docs/memory.md` section 12 |
| A region's site, public for the test | `crates/dz_c/src/lib.rs`: `region_site`; used by `lower.rs`'s `open_region` |
| The slot test | `crates/dz_c/tests/region_sites.rs` |
| The sites it checks | `tests/run/region_stack/src/main.dz`: `frame_a`, `second_frame_sharing_a_slot` |
| The gate's forms and memory mark | `tools/bench_ab.py`: `FORM_INPUT`, `forms`, `marks` |
