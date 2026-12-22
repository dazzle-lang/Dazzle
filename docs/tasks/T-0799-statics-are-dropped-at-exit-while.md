---
id: T-0799
title: Statics are dropped at exit while other threads still use them
milestone: M19
status: done
kind: bug
area: concurrency
---

From the audit of 2026-12-22, [AUD-16](../audit-2026-12-22.md#aud-16): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**The rule is settled**: D-0186 (2026-12-22).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lib.rs`, about line 611

**Done** (2026-12-22, r326): r326, by D-0186. The runtime counts the threads `spawn` started that have not ended (`dz_threads_running` in `crates/dz_c/src/runtime.rs`), and `dz_statics_drop` returns at once unless `dz_statics_unused()`: the count is zero and no `parallel` block is open. It needs no test of which thread is ending the program: one that `spawn` started and that calls `exit` is itself counted.

A thread counts as ended after its `#[thread_local]` statics are dropped, since such a drop may use the program's other statics. So a thread of the runtime's own drops them itself now, before it is uncounted, and not in the system's callback, which runs later. Threads a C library started still use the callback.

`tests/run/exit_beside_a_thread`, `exit_on_a_thread`, `exit_in_parallel` and `exit_after_threads`, the last where the statics are dropped, in order. Each was run 60 times in a release build and 15 under each of clang's ThreadSanitizer, GCC's, and AddressSanitizer, all clean; CI's ThreadSanitizer job runs them, as every program that starts a thread. Starting a thread costs the same (`short_threads`, 412 ms and 415 ms).

**Not run on Windows, macOS or the web here**, where a thread's end is code of its own; CI runs the four programs on the first two.
