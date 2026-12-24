---
id: T-0515
title: Profiler: lock waits, thread start costs, drops per type
milestone: M14
status: done
kind: feature
area: tooling
---

Part of T-0442's design (settled 2026-12-09): asked for in the first report by the user.

Time each thread waits on each `Mutex`, by the line that locked it; how long each thread
took to start and to join; time spent in each type's drop and how many ran, measured by the
compiler around the drop calls it emits, as it measures functions (T-0510).

## What was done

Spec §16.7 says what the report has. The JSON gained `drops`, `waits`, `thread_starts` and
`timed_drops`; no field was renamed.

- **Drops.** Both times are told: a type's own, less the timed drops inside it, and with them,
  a type inside itself counted once. Timed in the drop glue, so structs and unions only; an
  optional, a tuple or an array is what is in it. A drop costs what a call does, and is left
  out of the times with the calls (the header's line now counts both). Not counted: an all-zero
  value of a type whose drop is all `std`'s (moved from, or empty), and `MutexGuard`'s drop,
  which would cost more to time than the lock.
- **Waits.** `std` is unchanged. In a profiled build the compiler calls another native for
  `mutex_lock` and `signal_wait`, chosen by which of `std`'s types the body belongs to. (Doing it
  under `#if PROFILE` in `std` moved `std`'s line numbers, which are in every build's C.) The
  line is `dz_prof_at`'s, the program's. The lock is tried first, and the clock read only when
  that fails.
- **Threads.** `spawn`, and the workers of `parallel`'s pool, by the line that started them.

**Covered**: `Mutex`, `Once`, a channel's queue, a shared region's lock, `recv` on an empty queue,
and the wait at the end of a `parallel` block or loop. **Not covered**: the runtime's own short
locks (the worker pool's, the pages', a type table's first fill, `--track-memory`'s), a pool
worker's wait for work, and a wait still under way when the program ends. Two mutexes locked at
one line are one row, since a `Mutex` has no name.

## What it costs

**Off, nothing**: the C of 12 programs, nine of `tests/run` and three of the bench, debug and
`--release`, is the same byte for byte, but for `dz_rt.c` and `dz_rt.h`, whose new text is all
under `#if DZ_PROFILE`: they preprocess to the same for Windows, Linux and macOS.

**On**: no bench program locks a `Mutex`, so a loop of 20 million uncontended locks was timed:
about 1 ns a lock more than the profiler before this in two runs, 5 ns in others on a busy
machine, and none of the 20 million was timed. The bench programs, `--release`, clang on
Windows, best of 5, in ms, on a machine others were using, so a few tens of percent are noise:

| Program | not profiled | profiled before | profiled now | drops timed |
|---|---|---|---|---|
| `server` (a channel) | 188 | 876 | 959 | 12.5 million |
| `ecs_frames` (`parallel`) | 533 | 3796 | 3845 | 1080 |
| `short_threads` (20,000 threads) | 923 | 1271 | 1356 | 40,005 |
| `words` | 399 | 553 | 537 | 0.4 million |
| `json` | 237 | 461 | 744 | 4.7 million |

`json` is the worst, 24% to 61% slower than profiled before over four measurements: it drops 4.7
million small values, one inside another.

## Checked

`tests/run`'s 107 programs with a drop of their own, a thread or a lock, `--release`, half with
clang and half with gcc: each prints and exits as its unprofiled build does, with no warning and
no leak. The tests of `crates/dz/tests/profile.rs` pass with clang, gcc, `cl` and the bundled TCC. On
Linux one program was built with `zig cc` (musl) and run, without the pool's AVX-512 copy,
which that `zig` cannot build; for macOS it was compiled only.

## Where the code is

| What | Where |
|---|---|
| Timing around a type's drop, and its name in the report | `crates/dz_c/src/glue.rs`: `time_drop`, `profile_type` |
| Which native a profiled lock or wait calls | `crates/dz_c/src/lower.rs`: `timed_wait` |
| The drop stack and slots | `crates/dz_c/src/runtime.rs`, `RT_H`: `dz_prof_drop_enter`, `dz_prof_drop_exit` |
| Waits by line and thread; each thread's times | `runtime.rs`, `RT_C`: "Waits (T-0515)", "Threads (T-0515)" |
| The JSON | `runtime.rs`: `dz_prof_write_drops`, `_waits`, `_starts` |
| The report as text, and runs added up | `crates/dz/src/profile.rs`: `Drops`, `Wait`, `Starts` |
| Tests | `crates/dz/tests/profile.rs`: `drops_are_timed_by_type`, `waits_and_threads_are_told_by_line`; `profile.rs`'s own |
