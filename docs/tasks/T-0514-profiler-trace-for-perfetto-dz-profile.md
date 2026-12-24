---
id: T-0514
title: Profiler: a trace for Perfetto, and dz profile diff
milestone: M14
status: done
kind: feature
area: tooling
---

Part of T-0442's design (settled 2026-12-09).

A trace Chrome's or Perfetto's viewer opens, written beside the report: zones and slow calls
on a timeline per thread, with the log's lines on it. And `dz profile diff a.json b.json`:
what got slower, bigger or more frequent between two runs, two commits or two builds.

## What was done

Built as above (spec §16.7, §17.3, r383). What nothing had settled is in D-0199, which the
user has since approved.

- **The events** are two rings of 131,072, one of zones and one of calls of 100 microseconds or more,
  4 MiB each, touched as they fill. A thread takes a place with one atomic addition. A timed call that
  is not slow costs one more comparison as it returns.
- **The trace** is written after the report, at exit or at a panic. The log's lines come from what
  T-0513 keeps. The events are sorted by thread and start, so one that would be half inside another,
  which a viewer draws wrongly, is found and given a track of its own.
- **`dz profile diff`** matches rows by name and file; where there are as many of one name in both, in
  order, so an edit above them changes nothing, and else by line.

## Where the code is

| What | Where |
|---|---|
| Slow calls and zones kept | `crates/dz_c/src/runtime.rs`: `dz_prof_slow_call`, `dz_prof_traced`, in `dz_prof_exit` and `dz_native_profile_zone_end` |
| The trace's file | `crates/dz_c/src/runtime.rs`: `dz_prof_write_trace` |
| What `dz run` says of it | `crates/dz/src/profile.rs`: `after_run`, `trace_for` |
| `dz profile diff` | `crates/dz/src/profile_diff.rs`; `crates/dz/src/profile.rs`: `command` |
| Tests | `crates/dz/tests/profile.rs`: `a_profiled_run_writes_a_trace`, `a_trace_is_bounded_and_written_at_a_panic`, `two_profiles_are_compared`; `profile_diff.rs`'s own |

## Not covered

- The trace is checked as JSON whose events nest, by the tests; no test opens it in Perfetto.
- At a panic or an `exit`, the calls still open on the other threads are not on the trace, only those
  of the thread that ended the program.
- Memory, waits and drops are in the report alone, not on the timeline.
- `dz profile diff` does not compare the threads the program started, nor print JSON.
