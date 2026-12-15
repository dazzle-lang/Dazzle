---
id: T-0659
title: spawn hands back a thread that never started when the system refuses one
milestone: M18
status: done
kind: bug
area: std
---

**Found 2026-12-15**, running the run corpus for the web (T-0501): `roguelike_sim` spun the CPU
for ten minutes at its hall of fame, whose keeper is a thread of its own.

**What was wrong.** The runtime's `thread_start` returns 0 when the system will not start a
thread (`pthread_create` or `_beginthreadex` failing), and `spawn` made a `Thread` of it
without looking. The program went on as if the thread ran, and waited for it forever at its
first `recv` or `join`. On a desktop it needs a process out of threads or memory; on the web,
built without Emscripten's threads (T-0503), it is every `spawn`.

**Fixed.** `spawn` panics when the handle is 0: `panic: cannot start a thread: the system
refused one`, and on the web `…: a web build has no threads yet` (`NO_THREAD`, under `#if
OS_WEB`). `parallel for` is untouched: the pool's workers already took 0 as "run every job on
this thread", so a web build runs them one after another.

**Where the code is**

| What | Where |
|---|---|
| `spawn`, `NO_THREAD` | `crates/dz_project/src/std/sync/thread.dz` |
| `dz_native_thread_start` returning 0; the pool taking 0 as no worker | `crates/dz_c/src/runtime.rs` (`dz_pool_start`) |
