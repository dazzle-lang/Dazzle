---
id: D-0152
title: "Once<T> and channels: a value built on first use, and one receiver with many senders"
status: decided
---

**Decided, 2026-12-06, by the user: spec §22.13, §22.14.** Built in
[T-0296](../tasks/T-0296-once-t-channel-in-std.md). D-0096 put both in `std` and gave them no
API; these were proposed with T-0296 and taken as proposed.

**`Once<T>`: built from a function, on first use.**

| | |
|---|---|
| **Making one** | `Once<T>(build)`, `build` a `fn() -> T`; a `static` may start as one, `static TABLE: Once<Table> = Once<Table>(build_table)` |
| **Reaching the value** | `get()` gives `&T`, building it first if no thread has: the first caller runs `build`, and any other that arrives meanwhile waits for it |
| **A second build** | There is none. Nothing sets a `Once`, so nothing can set one twice |
| **Reentrancy** | `build` reaching its own `Once` waits forever, as a mutex locked twice does |
| **Crossing threads** | `Share` and `Send` when `T` is both, since one thread builds the value and every thread reads it |

Not chosen: an empty `Once<T>()` and a `set(v)` that fails the second time (Rust's
`OnceLock`). A value made where it is declared has no state in which it is missing, so a
reader never asks whether it is there.

**A channel: many senders, one receiver, unbounded.**

| | |
|---|---|
| **Making one** | `let (tx, rx) = channel<T>()`: a `Sender<T>` and a `Receiver<T>` |
| **Sending** | `tx.send(v)` never waits. It gives `false`, and drops `v`, once the receiver is gone, so a producer knows to stop |
| **More senders** | `tx.clone()`, each `Send`, so each `spawn`ed thread is given its own |
| **Receiving** | `rx.recv()` waits for a value and gives a `T?`: `none` once every sender is gone and nothing is left. `rx.try_recv()` does not wait, and gives `none` when nothing is there now |
| **Crossing threads** | `Sender<T>` is `Send` and `Share`, and `Receiver<T>` is `Send`, when `T` is `Send`. Neither holds an `Rc`, which `spawn` refuses (§22.4) |

Not chosen: a bounded channel, whose `send` waits when it is full, and several receivers.
Either can be added beside this one without changing it.
