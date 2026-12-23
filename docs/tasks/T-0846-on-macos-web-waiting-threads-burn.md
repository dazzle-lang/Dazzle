---
id: T-0846
title: On macOS and the web, waiting threads burn a core
milestone: M19
status: done
kind: bug
area: runtime
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-55](../audit-2026-12-22.md#aud-55): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/runtime.rs`, about line 2389

Done 2026-12-23. `Mutex` and a channel's `recv` sleep everywhere now: `dz_wait_on` and `dz_wake_on` in
`crates/dz_c/src/runtime.rs` are the futex on Linux and, on every other POSIX system, a list of sleepers, each
with a `pthread_cond_t` of its own, in one of 16 buckets by the word's address. Not `os_sync_wait_on_address`:
that is macOS 14.4's, so the list would be needed beside it, and only a wait that sleeps goes through it.

Measured on the web, under node: four threads in `recv` for a second kept four cores busy (5.7 s of CPU time)
and keep none (1.7 s, which is the page's main thread sleeping: a browser does not let that one block). macOS
has not been measured; CI runs `tests/run/waiting_sleeps` there, which fails when 1.2 s of waiting takes 0.6 s
of CPU time or more.
