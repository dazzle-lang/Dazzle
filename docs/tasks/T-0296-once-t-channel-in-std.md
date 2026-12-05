---
id: T-0296
title: Once<T> and a channel in std
milestone: M19
status: open
kind: feature
area: concurrency
---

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
