---
id: T-1502
title: A project whose link failed once is built without link-time optimisation for good
milestone: none
status: done
kind: bug
area: tooling
filed: 2026-12-28
---

A release build whose link fails with link-time optimisation is made without it, and the failure is remembered for that project and compiler, since some toolchains
cannot link with it (T-0183). Any failure was taken for that: a linker killed (exit code 143), one out of memory, an output folder not there. 32 such markers were on
the machine that found it, none of a toolchain that cannot. From then on every build of the project was without it, with a note, and the note's way out, to delete the
marker, did nothing: the program was up to date.

It was found because `astar`, on one side of `tools/bench_ab.py`, took 390 ms where the same compiler's other build took 293, and a change was thought to have made it
faster (T-0437).

## What was done

- A link that fails with it is tried once more as it is.
- One that fails twice is remembered for a day, not for good.
- The marker is an input of the build, as a source file is, so the program is built again once it is deleted.
- `tools/bench_programs.py`, and `bench_ab.py` through it, stop at a build made without it.

## Where the code is

| What | Where |
|---|---|
| the link, and the marker | `build` and `in_force` in `crates/dz/src/cbuild.rs` |
| the test | `a_link_that_failed_once_keeps_link_time_optimisation` in `crates/dz/tests/run/compilers.rs` (Unix: the compiler is a script) |
