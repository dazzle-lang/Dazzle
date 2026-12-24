---
id: T-0513
title: Logging: log_debug!, log_info!, log_warn!, log_error!, --log, a sink; panic! through the log
milestone: M14
status: done
kind: feature
area: tooling
---

Part of T-0442's and T-0445's design (settled 2026-12-09).

`log_debug!`, `log_info!`, `log_warn!`, `log_error!`: format strings checked as `println!`'s
are, the location added, a call below the run's level compiling to nothing; the level picked
by `dz run --log debug` (a manifest key later, T-0445). A sink the program may replace at
start, standard error by default, so a game shows its log in its own console. With the
profiler on, each line is kept with its time and thread, for the trace (T-0514) and the API
(T-0512). `panic!` writes its message and stack trace to the log above `error`, flushes the
log and the profile's report, and aborts as before; it reaches standard error even when the
sink is replaced. This one changes the language's spelling: a §21 row.

## What was done

Built as above (spec §12.9, §9.8, §16.7, §17.3, r382). What nothing had settled is D-0199,
which the user has since approved.

- **The level is `std`'s**, a constant chosen by its flags `LOG_DEBUG` to `LOG_ERROR`, which `--log`
  turns on as `--profile` turns on `PROFILE`. The checker reads the constant and lowers a call to an
  `if` on `true` or `false`, so ownership sees the same program at every level, and the C backend,
  which already leaves out the side of an `if` known not to run, writes nothing for one below it.
- **A line is built in the formatter's own 512 bytes** and given whole to the log; what is longer is
  kept by the runtime, in C's memory, freed after. It was a `String` on the heap at first, and then
  every formatting macro was refused in `#[no_heap]` code, since any formatter might have reached it.
- **A panic** is written to standard error, then told to the sink, then the profile is written. A
  second thread that panics meanwhile waits for the first to end the program.

## Where the code is

| What | Where |
|---|---|
| The macros' names | `crates/dz_ast/src/lib.rs`: `INTRINSICS`, `FORMAT_MACROS` |
| Checking and lowering | `crates/dz_check/src/check/format.rs`: `format_macro`, `log_call`, `logged` |
| `Log`, `LogLevel`, the level | `crates/dz_project/src/std/log/`; the flags in `crates/dz_project/src/lib.rs`: `log_flag` |
| A line kept while it is built | `crates/dz_project/src/std/core/formatter.dz`: `line`, `end_line`; `crates/dz_c/src/runtime.rs`: `dz_native_log_keep` |
| `--log` | `crates/dz_driver/src/cfg.rs`: `Log`; `crates/dz/src/main.rs`: `log_level` |
| The sink, standard error, a panic | `crates/dz_c/src/runtime.rs`: `dz_native_log_write`, `dz_native_log_stderr`, `dz_abort`, `dz_tell_panic` |
| The lines a profile keeps | `crates/dz_c/src/runtime.rs`: `dz_prof_log`; `crates/dz_project/src/std/profile/profile.dz`: `log` |
| Tests | `crates/dz/tests/log.rs`, `tests/run/logging`, `tests/errors/log_*.dz` |

## Not covered

- A stack overflow is on standard error alone, not told to the sink: it is reported from a stack of
  its own with little room.
- A library built from Dazzle (`dz build` of a shared one) has a log of its own, with its own sink.
- A key in `dazzle.toml` for the level is T-0445's; `[build]` has none, though `flags` on `std` works.
