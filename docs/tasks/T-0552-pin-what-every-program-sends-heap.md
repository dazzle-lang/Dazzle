---
id: T-0552
title: Pin what every program sends to the heap or a shared region, so a placement change is seen the day it lands
milestone: M22
status: done
kind: feature
area: memory
---

**Done on 2026-12-10.** The tests checked that a program's results were right, not where its
memory went: a change that sent something new to the heap passed every test. T-0550's stale
rule (a container lent through a function value lost what was stored into it) sent
`ecs_frames`' command buffer to the heap from r120 for about a month, and was found only by
reading `dz placements --heap` for that one program by hand.

Placement is decided at compile time and is the same on every host, so it can be a snapshot.
`what_the_corpus_sends_out_of_a_region_is_pinned` walks `examples/`, `tests/run` and
`tests/bench_programs` and records, per program, every site the proposer puts on the heap or in
a shared region, with its reason and the line it escapes at, as `dz placements --heap` prints
it: 296 sites in 172 programs. Std's own sites are left out, as the CLI leaves them out: they
are the same in every program. A change to placement, to std, or to a program that sends
something new out of a region, or takes something back into one, now fails the test and is
accepted with `cargo insta review` or fixed.

Programs that import C++ headers (30) are left out, since what libclang reads depends on the
host. Every other program must check clean, so none drops out of the snapshot unseen.

Checked: with T-0550's fix reverted the test fails, and passes with it.

## Where the code is

| Piece | Location |
|---|---|
| The test | `crates/dz_flow/tests/placement.rs`: `what_the_corpus_sends_out_of_a_region_is_pinned` |
| Its snapshot | `crates/dz_flow/tests/snapshots/placement__what_the_corpus_sends_out_of_a_region_is_pinned.snap` |
| What it prints, from the CLI | `crates/dz/src/main.rs`: `cmd_placements` (`--heap`, T-0548) |
