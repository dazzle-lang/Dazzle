---
id: T-0510
title: Profiler: --profile times every function, and a report at exit
milestone: M14
status: open
kind: feature
area: tooling
---

Part of T-0442's design, settled by the user on 2026-12-09: the first piece, on which the
others build.

**What it is.** `dz run --profile`, `dz build --profile` and `dz test --profile` (with
`--release` for a release build) make the compiler put an entry and an exit around every
function's body: a read of the cycle counter and a few stores into a table of the thread's
own. `std`'s `PROFILE` flag goes on with it. At exit the runtime writes
`build/profile/<name>.json`, and `dz` turns it into `build/profile/<name>.txt`: the run's
time, its peak memory and page faults, and the hottest functions by their own time and by
the time with what they call, with call counts, merged over every thread.

- Functions the C compiler would inline (`#[inline]`) are not timed, and their time is their
  caller's.
- A function's every way out is timed: each `return`, the end of its body, and `!->`'s
  failures; a panic ends the run, and the report is still written (T-0513 adds the log).
- Off, nothing changes: no entry, no exit, no table.

**Done when** a profile of the benchmarks names their known hot functions (`json`'s parser,
`words`' hash map), a test pins the report's shape, and the generated C still compiles
warning-clean with clang, gcc and `cl`.
