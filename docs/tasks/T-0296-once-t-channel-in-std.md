---
id: T-0296
title: Once<T> and a channel in std
milestone: M19
status: done
kind: feature
area: concurrency
---

**Done, 2026-12-06 (r209, D-0152)**, with the APIs the user chose that day: `Once<T>(build)`,
built on first use by whichever thread asks, and an unbounded channel with many senders and
one receiver, `channel<T>()`. `Once` takes the `Mutex` lock word and an `Atomic<bool>`, and
keeps its value on the heap, since a static of one outlives every region. The channel's ends
share a heap block with the queue (a `Deque`), its lock, a signal the receiver waits on, and
which ends are left; the last end to go frees it. The signal is new in the runtime:
`dz_native_signal_wait` and `dz_native_signal_notify`, a futex on a count on Linux, a yield
loop elsewhere, and a condition variable beside the SRW lock on Windows. A `static` may now
start as a function's name, which is what a `Once` is built with (§7.7).
`tests/run/channels` runs eight threads on one `Once` and three senders on one channel, and is
clean under ThreadSanitizer with clang and gcc, regions on and off and with the tracker.

**Missing.** M19's criterion (§19) lists "`Mutex`, atomics, `Once` and a channel are in
`std`". The first two are; `Once<T>` and a channel are not built, and no task held them
until 2026-11-29. Spec §22.1 and §22.2 name both as types that synchronise and are `Share`.

**What D-0096 settled.** `Once<T>` is built once and then read-only, for a table built at
startup and read everywhere, and may be a `static` with no `#[main_thread]` mark. A channel
is how a `spawn`ed thread, which can borrow nothing, gets inputs and sends results back.

**Open: their APIs**, as `Mutex`'s was proposed when built
([D-0114](../decisions/D-0114-mutex-t-lock-returns-guard-that.md)). `Once<T>`: how it is
built from a `static` initialiser, and what a second `set` does. A channel: one producer or
many, bounded or not, what `recv` says when every sender is gone.

## Where the code is

| Piece | Location |
|---|---|
| The model to follow | `crates/dz_project/src/std/sync/mutex.dz`, `mutex_guard.dz`, `synchronises.dz` |
| Native lock and atomics | `crates/dz_c/src/runtime.rs` (`dz_native_mutex_lock`, `dz_native_mutex_unlock`, the atomics) |
| A static that needs no mark | `is_static_initialiser` in `crates/dz_check/src/check.rs`; the private trait `Synchronises` |
| Listing a new `std` file | `STD_SOURCES` in `crates/dz_project` |
| `Once<T>` | `crates/dz_project/src/std/sync/once.dz`, `once_slot.dz` |
| The channel | `std/sync/channel.dz`, `channel_state.dz`, `sender.dz`, `receiver.dz` |
| The signal | `dz_native_signal_wait`, `dz_native_signal_notify` in `crates/dz_c/src/runtime.rs` |
| A static that starts as a function | `is_static_initialiser` (`FnItem`) in `crates/dz_check/src/check.rs` |
| Tests | `tests/run/channels`; `first_square` and `sent_and_received` in `tests/workspace/typed` |
