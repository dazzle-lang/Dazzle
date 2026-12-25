---
id: T-1164
title: A thread_local static holds a value only the main thread may drop
milestone: M19
status: done
kind: bug
area: threads
filed: 2026-12-24
---

Each thread builds its own `#[thread_local]` static when it first touches it, and drops it as the thread ends. One of a type whose
`drop` is `#[main_thread]` was accepted, so the drop ran on every thread that touched it. Found while looking at the threads
audit's CT-06.

## Where the code is

| What | Where |
|---|---|
| a static's own check | `settle_main_thread_value` in `crates/dz_check/src/check/main_thread.rs` |

**Done** (2026-12-25). A `#[thread_local]` static whose type has a `#[main_thread]` drop, anywhere in what it holds, or whose
constructor is `#[main_thread]`, is `DZ0592`, at its initialiser. A plain static of one is the main thread's, as before, and
is dropped there at exit (D-0186).

Tried: the type itself, a `List` of it, an optional of it, a union's payload, a generic struct's field, an array; a `#[main_thread]`
constructor; one whose generic's `drop` builds one; a `Mutex` of it; an empty one that is never touched (refused too: what
touches it is not known here).

Test: `tests/errors/thread_local_of_the_main_thread`.
