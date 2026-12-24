---
id: T-0442
title: 'A profiling API a running program reads: allocations, memory, drops, zones'
milestone: M14
status: open
kind: feature
area: tooling
---

**Asked for by the user on 2026-12-06**: an API a game or an engine reads while it runs, to
draw its own graphs (with ImGui, say): whether it is allocating and how much, memory in use
and its spikes, CPU time, and whether some drop is costly. `dz placements` says where memory
goes at compile time; nothing says what a running program does with it. `--track-memory`
counts allocations and finds leaks and double frees, but only reports at exit.

**What it is.** Running totals in `std`, which the program reads when it likes. `std` has
no idea of a frame (see the rule against domain concepts in `dz` and `std`): the program
takes two readings and subtracts.

```dz
let before = Profile::now()
update(&mut world)
let spent = Profile::now() - before
graph.push(spent.heap_bytes)
```

- **allocations**: count and bytes, heap against regions, in total and per allocation site
  (the site `dz placements` names, so a spike points at a line and its reason);
- **memory**: resident memory, heap bytes in use, region bytes in use, and the peaks;
- **drops**: time spent dropping, per type;
- **zones**: the program's own named zones, `#profile("physics") { … }`, for CPU time per
  system, on every thread.

Off, it costs nothing: a build flag turns the counting on, and `Profile::now()` then reads
zeros. A report at exit and a trace an outside viewer reads (Tracy, Chrome's) can come later,
built on the same counters.

**To settle while designing** (the user's): the names, the flag, and how per-thread counts
are merged (the allocator already counts per thread for `--track-memory`).

| Where the code is | |
|---|---|
| The memory tracker `--track-memory` uses | `crates/dz_project/src/std/memory/tracker.dz` |
| What placement decided, per site | `dz placements`, `crates/dz/src/main.rs`; `crates/dz_flow/src/placement.rs` |

**Scope, settled with the user on 2026-12-06 (T-0445):** first what `std` can do behind its own flag, `std::PROFILE`, the compiler unaware: allocation counts and bytes (heap against regions), memory in use and peaks, named zones. Time spent dropping per type, and allocations charged to the program's line rather than `std`'s, need the compiler to emit more; they come later, as a profile key, if the zones are not enough (a slow drop already shows in its zone's time).

## The profiler first, in the language, for the developer and for agents (the user, 2026-12-09)

"I think the profiler should be done first, we are already using profiler for a lot of
stuff, so I think we should just implement it on the language right away. The profiler needs
to be very useful, agents can just run a program with profiler forced turned on and also with
logging on to see what is happening, and be able to see where is the memory usage, the
slowness and be able to detect problems quickly and efficiently."

And, on what this is for: "I want the language to be self sufficient ... Every language has a
complicated process to profile the app, involving wrapping calls and manually measuring the
runtime of a function, or simply using external tools for that. In dazzle, I can do that
directly, and also be able to have information inside the game for example in an imgui
window, the same with the logging. So an agent can profile the game to quickly see if
something needs to be improved, see the logs, but the developer can also do so himself."

So: **one set of counters, kept by the language, read two ways**: by the game while it runs,
to draw them (the API above, as decided on 2026-12-06), and by `dz` at exit, as a report an
agent or the developer reads, with no change to the program. Neither needs a tool outside
Dazzle, nor a timing call wrapped around a function by hand. Until now every profile here
was taken with outside tools (callgrind, perf, Visual Studio's collector), each read by hand.

This grows the scope settled on 2026-12-06 just above, which kept the compiler out: time per
function, measured with nothing written in the program, needs the compiler to emit it.

### Proposal

**What is counted, with the profiler on:**

- **Time per function**: the compiler puts an entry and an exit around each function's body
  (a read of the cycle counter, two stores), so every call is counted exactly, on every
  target, the web, TCC and MSVC included, with no symbol reading and no OS sampling API.
  Functions the C compiler would inline (`#[inline]`, or a leaf of a few statements) are
  left out and charged to their caller, so the smallest functions are not made to look slow.
  Sampling could come later beside it.
- **Zones** the program names, `#profile("physics") { … }`, on every thread.
- **Memory**: allocations by the Dazzle line that asked for them (the compiler passes the
  site as it passes `#location`), heap against region, count and bytes; memory in use and
  its peak, and what was live at the peak, by line; each region site's peak; leaks, as
  `--track-memory` finds them.
- **The log**: `log_debug!`, `log_info!`, `log_warn!`, `log_error!` (T-0445), each line kept with its
  time and thread.
- **Asyncify's cost**, on the web (T-0500): see below.
- **Lock waits**: time each thread waits on each `Mutex`, by the line that locked it.
- **Threads**: how long each thread took to start and to join.
- **Drops per type**: time spent in each type's drop, and how many ran, which the compiler
  measures around the drop calls it emits, as it measures functions.

**Read by the game while it runs**: `Profile::now()` and its differences, as above, and the
same tables the report prints: the hottest functions since a reading, allocations by line,
the zones, the log's latest lines, so an ImGui window shows them per frame. The log's sink
is the program's to replace, so a game shows its log in its own console (T-0445). With the
profiler off, the API reads zeros and a zone is the plain block.

**Read by `dz` at exit**: `dz run --profile` and `dz test --profile` turn it on for that run,
nothing in the program changed, and `--log debug` picks the log's level. At exit:

- `build/profile/<name>.txt`, to read: the run's time, peak memory and page faults; the
  hottest functions, by their own time and with what they call, with call counts;
  allocations by line; what was live at the peak; region sites' peaks; leaks; zones; per
  thread where it differs; Asyncify's share.
- `build/profile/<name>.json`, the same for an agent or a tool, and `dz profile diff a.json
  b.json`: what got slower, bigger or more frequent between two runs.
- A trace Chrome's or Perfetto's viewer opens: zones and slow calls on a timeline per
  thread, with the log's lines on it.

**Asyncify's cost, measured in the build that has it** (the user: "the profiler would say
that asincify is using 1ms per frame"). It has two parts:

- **Unwinding and rewinding at each yield**: when the loop yields, Asyncify unwinds the
  stack back to the browser, and on the next frame rewinds it to where it was. The profiler
  takes the time at the yield, when the unwind reaches the browser, when the browser wakes
  it, and when the rewind is back at the yield (the two middle ones through Emscripten's
  JavaScript hooks), so this part is measured, per frame.
- **The instrumented functions' own overhead**: every function that can reach a yield checks
  Asyncify's state after its calls, every time, yielding or not. Emscripten can list which
  functions it instrumented; the profiler knows their call counts; a per-call cost measured
  once at start-up turns the two into an estimate. This part is estimated, and the report
  says so.

The report and the API give both, per frame of the program's own (a zone, since `std` has no
idea of a frame): "Asyncify: 1.1 ms a frame, 0.6 measured at the yield, about 0.5 spread over
41 functions", which is what removing it would save. Its size is the `.wasm`'s, which the
report gives beside it.

### Settled by the user (2026-12-09)

- **The name is `--profile`**, for the profiler; T-0445's named builds give it up.
- **Four log levels** (T-0445): `log_debug!`, `log_info!`, `log_warn!`, `log_error!`, named
  for what they do: a bare `error!` read too much like `error(…)` (§9.1), which fails a `!->`
  function, so `error!("could not read {}", path)` would only log where the function was
  meant to fail (the user's worry, 2026-12-09; `std` is one module, so a `log::` prefix
  would not be enforced). `log_error!` reports a
  failure the program handles and carries on from, such as a file it could not read. What it
  cannot carry on from is a `panic!`: the user first chose a fifth level, `fatal!`, for that,
  then dropped it ("still don't see any issue with having just panic instead of panic and
  fatal. Even on a missing data file, should give a trace to see where it's being called").
- **The first report has lock waits, thread start costs and drops per type too**, above.

- **Profiling a release build is `dz build --release --profile`** (the user chose it): the
  user had asked "maybe we do like cpp: --flags PROFILE, so that it can also use our custom
  project flags", and `--flag NAME` exists for one build, any package's flag, as C++'s `-D`.
  But the compiler emits the timers, and the user's rule of 2026-12-06 is that it never looks
  for a flag by name (T-0445). So `--profile` is a switch the compiler reads, which also turns
  `std`'s `PROFILE` flag on, and `--flag` turns on every other.
- **`panic!` is the one way a program stops**, and it goes through the log: it writes a
  record above `error`, so a game's own console, a log file and the profile's timeline show
  it with its stack trace, then flushes the log and writes the profile's report, so the run
  that crashed is the one an agent can read, and then aborts as it does today, where a
  debugger stops and `dz test` counts a failure. It reaches standard error even when the
  game has replaced the log's sink, since a crash must never be lost in a window that is
  closing.

| More of where the code is | |
|---|---|
| Where a function's C is emitted, for its entry and exit | `crates/dz_c/src/lower.rs` |
| `#line`, which native profilers read | `crates/dz_c/src/ir.rs` (spec §16.3) |
| The compiler's own `--timings`, the shape of a report | `crates/dz/src/main.rs` |
| Build profiles and log levels | T-0445 |
| Asyncify and the frame loop on the web | T-0500 |

## Built as

T-0510 (`--profile`, function times, the report), T-0511 (memory by line), T-0512 (the API
a running program reads), T-0513 (logging, and `panic!` through the log), T-0514 (the trace,
`dz profile diff`), T-0515 (lock waits, threads, drops), T-0516 (Asyncify, after the web
builds). This task closes with the last of them, T-0516, which is still open.

**Zones as a block, `#profile("physics") { … }`** (the user, 2026-12-24, D-0198), in place of the
value `Profile::zone` returned (spec §12.7, §16.7). It reads better, and says where the zone ends.

| Where `#profile` is | |
|---|---|
| Read as a statement, and refused elsewhere | `crates/dz_parse/src/macros.rs`: `at_profile`, `parse_profile`, `profile_not_a_statement`; `ast::ProfileStmt` |
| Its block with a guard as the first local | `crates/dz_check/src/check/stmts.rs`: `profile_stmt` |
| The guard, private to `std` | `crates/dz_project/src/std/profile/zone_guard.dz`, `zone_started.dz` |
| Hover | `crates/dz_lsp/src/ide.rs`: `info_at` |
| Tests | `tests/run/profile_blocks`, which `crates/dz/tests/profile.rs` also builds with `--profile` and as plain blocks; `tests/errors/profile_*.dz`, `macro_named_profile.dz`; `tests/{parse,fmt,expand}/profile.dz` |

The compiler knows a build with the profiler by `std::zone_started`, which is declared under
`#if PROFILE`. In any other build a name that is more than text or a constant is kept under an `if`
that never runs, so that no build accepts what another refuses.
