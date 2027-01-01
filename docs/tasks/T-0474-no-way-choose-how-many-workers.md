---
id: T-0474
title: No way to choose how many workers run parallel code
milestone: M19
status: done
kind: design
area: concurrency
---

**Done 2027-01-01 (r560, D-0288, spec §22.3): `parallel(n)`, for one loop or block.** The owner chose that over a variable for the whole run, which was what this task proposed below.

The checker makes a `let` of the number before the statement, a local of its own, so what it calls, makes and frees is a plain `let`'s, and nothing that follows values had to learn of it; under a `defer` the two are a block. The run time cuts a loop into no more
than `n` ranges. A block with more calls than `n` gives the pool `n` jobs, each of which takes the next call until there is none. `tests/run/parallel_at_most` counts the threads that are in at once.

## As it was filed

Found 2026-12-07 in an agent run that wrote a predator–prey simulation in Dazzle from a
spec (`~/Documents/llm-bench/ecosim-dz`). The spec asked that the output not depend on how
many threads run. To check that, the agent looked for a way to run the program on one
worker, then on several: `dz doc search thread count workers environment`, `dz doc search
workers pool cores` and `dz api search thread` found nothing, so it ran `strings` on the
`dz` binary, found `sysconf(_SC_NPROCESSORS_ONLN)` in the runtime, and pinned the program to
1, 2 and 4 cores with `taskset`. That took about 30 seconds of a four-minute run, and
`taskset` exists only on Linux. The Rust version of the same program took the thread count
as an argument and tested it directly.

§22.3 says the pool has one worker per core, and a `parallel for` is cut into one range
per core. Nothing lets a program, a test or a user choose otherwise: to run on one worker to
compare, to leave cores to another process, or to reproduce a report from a machine with
a different count.

**Recommended:** an environment variable read once when the pool starts, `DZ_WORKERS=N`,
that stands in for the core count in both places (the pool's size and how many ranges a
`parallel for` is cut into); `DZ_WORKERS=1` runs everything on the calling thread. Unset, or
not a positive number, keeps today's behaviour. It is a property of a run, not of the
program, so it changes no Dazzle program's meaning, but it is something users rely on, so
§22.3 says it, `dz doc search workers` finds it, and the agent guide's testing section uses
it. A test runs a `parallel for` program with `DZ_WORKERS=1` and `=3` and compares.

The other way, a `std` call such as `set_workers(n)` before the first parallel code, can
come later if a program needs to decide this itself.

## Where the code is

| What | Where |
|---|---|
| The number, before the statement | `parallel_at_most` in `crates/dz_check/src/check/parallel.rs`, `at_most` in `dz_hir`'s `For` and `Parallel` |
| What the C is given | `parallel_at_most` in `crates/dz_c/src/lower/parallel.rs` |
| The run time | `dz_native_parallel_run` and `dz_parallel_range` in `crates/dz_c/src/runtime/workers.c` |
