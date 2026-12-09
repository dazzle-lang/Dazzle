---
id: T-0513
title: Logging: log_debug!, log_info!, log_warn!, log_error!, --log, a sink; panic! through the log
milestone: M14
status: open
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
