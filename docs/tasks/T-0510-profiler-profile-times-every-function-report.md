---
id: T-0510
title: Profiler: --profile times every function, and a report at exit
milestone: M14
status: done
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

**Done (2026-12-09).** As designed, with two findings from measuring it (`docs/log/
tooling.md`): a body of under 40 expressions is not timed, as an `#[inline]` one is not,
since the C compiler inlines it and timing it made `json`'s profile rank its whitespace
skipper first; `main` and each `#[test]` are timed whatever their size. And each call's
measured cost to its caller is left out of the caller's time. Spec §16.7, r234.

## Where the code is

| What | Where |
|---|---|
| The entry and the exit put around a body, the site, which bodies are timed | `crates/dz_c/src/lower.rs`: `Lower::function`, `time_body`, `small_body`, `root_of_a_run`, `profile_name` |
| The report's path into the header (`DZ_PROFILE`, `DZ_PROFILE_PATH`) | `crates/dz_c/src/lib.rs`: `emit`'s `profile`, `c_string_text` |
| The tables, the clock, the calibration, the JSON, the panic's report | `crates/dz_c/src/runtime.rs`: `dz_prof_*` in `RT_H` and `RT_C`, `dz_abort` |
| `--profile`, `std`'s `PROFILE` flag | `crates/dz/src/main.rs`, `crates/dz_driver/src/cfg.rs` (`BuildOptions::profile`), `crates/dz_project/src/lib.rs` (std's `flags`) |
| The build's folder and the report's path | `crates/dz/src/cbuild.rs`: `cmd`, `profile_path`, `write` |
| The text report, `dz profile`, `dz test`'s sum | `crates/dz/src/profile.rs`; `cmd_harness` in `main.rs` |
| Tests | `crates/dz/tests/profile.rs`, `profile.rs`'s unit tests |
