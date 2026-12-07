---
id: T-0474
title: No way to choose how many workers run parallel code
milestone: M19
status: open
kind: design
area: concurrency
---

**Needs the user's call** on whether a knob exists and what it is called; the
recommendation below is ready to build as written.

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
| The core count, POSIX and Windows | `dz_core_count` in `crates/dz_c/src/runtime.rs` (two versions, near lines 2320 and 2337) |
| The pool's size | `dz_pool_start`, same file (near line 2443) |
| How many ranges a `parallel for` is cut into | same file, near line 2501 |
| Spec | §22.3 ("The workers", and the ranges a loop is cut into) |
| Run tests of parallel code | `tests/run/parallel_for`, `tests/run/parallel` |
