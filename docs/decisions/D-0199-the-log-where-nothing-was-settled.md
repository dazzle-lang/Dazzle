---
id: D-0199
title: The log: its default level, its sink, and what a panic does with it
status: open
---

**Open: the user has not confirmed these.** The user settled the four macros, `--log`, that a call
below the level compiles to nothing, a sink the program may replace, standard error by default, and
that `panic!` goes through the log above `error` and reaches standard error whatever the sink is
(T-0442, T-0445, 2026-12-09). What T-0513 chose, to build it, each with what else it could be:

- **`info` is said without `--log`, in every mode.** The other way is `debug` in a debug build and
  `info` or `warn` in an optimised one, which makes the same command print something else with
  `--release`.
- **No level turns the log off.** `--log error` is the least. `off` would be one more flag.
- **The level is the build's**, so `--log debug` builds the program again. It is settled that a call
  below the level compiles to nothing, which leaves no level to raise in a program already built.
- **A line on standard error is `warn: no save to load (src/main.dz:12:5)`**: no time, thread or
  colour. The profile keeps the first two.
- **`Log::set_sink(f)` takes a plain function**, `fn(LogLevel, &str, SourceLocation)`, called on the
  thread that logged. A closure would have to live as long as the program, and calling it on one
  thread would need a queue, and a lock around it would deadlock a sink that waits for another
  thread. A program that wants one thread's own console keeps the lines in a `Mutex`.
- **A line logged inside the sink goes to standard error.** It could be dropped, or be refused.
- **Two names in `std`, `Log` and `LogLevel`**, the second with a fifth variant, `Panic`, that no
  macro writes. A type of the program's own called `Log` is found before `std`'s, as for any name.
- **`#[no_heap]` code may log**: a line over 512 bytes is kept in memory the runtime takes from C.
  It could be refused there, or cut as a panic's message is.
- **The place may be passed last**, as to `panic!`, so a helper logs its caller's line.
- **A panic's text is its message and, in a debug build, its stack under it**, 4096 bytes at most;
  the sink is told of the first panic only, and after standard error has it, so nothing the sink
  does can lose it. A sink that waits more than a second for a lock is given up.
- **The profile keeps the last 8192 lines, or 4 MiB**, and 4096 bytes of each; `Profile::log(most)`
  reads them, where `Profile::tables()` could have had one more list.
