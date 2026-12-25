---
id: T-1161
title: MutexGuard is Share where its value is only Send
milestone: M19
status: done
kind: bug
area: threads
filed: 2026-12-24
---

A `MutexGuard<T>` was `Share` wherever `T` is `Send`, since its field is a `&Mutex<T>`, which is. Its `get` gives `&T`: two
threads that read one guard read a `Receiver`, or a C library's object, at once. A counter in C read so by a `parallel
for` lost half its counts. The guard was `Send` too, and so unlocked, or was changed, on a thread that had not locked it.
Found by the threads audit (CT-07).

## Where the code is

| What | Where |
|---|---|
| the guard's two `impl`s | `crates/dz_project/src/std/sync/mutex_guard.dz` |
| the trait no type has, for "never" | `crates/dz_project/src/std/sync/unlockable.dz` |
| how a type's answer is worked out | `named_crosses` in `crates/dz_check/src/threads.rs` |

**Done** (2026-12-25). `MutexGuard<T>` is `Share` where `T` is, and never `Send`. A guard is given to no thread by value or as
`&mut`; a `parallel` block may read one by `&` where `T` is `Share`, and the lock is still the first thread's.

**Every type in `std`**, and why its answer is right. "By its fields" is the compiler's own answer (§22.2):

| Type | `Send` | `Share` | Why |
|---|---|---|---|
| `Atomic<T>` | yes | yes | `T` is a plain number, read and written by atomic instructions alone |
| `Mutex<T>` | `T: Send` | `T: Send` | one thread at a time reaches the value, so it is moved between them and never read at once |
| `MutexGuard<T>` | never | `T: Share` | it gives out `&T`; the thread that locked is the one that unlocks |
| `Unguarded<T>` | as `&mut T` | as `&mut T` | what the reader `or` gives of a lock's own value, by its fields |
| `Once<T>` | `T: Send + Share` | `T: Send + Share` | one thread builds the value and every one reads it, and any may drop it |
| `Sender<T>` | `T: Send` | `T: Send` | a channel's queue is locked, and a value goes from one thread to another |
| `Receiver<T>` | `T: Send` | never | one thread takes from it: `recv` through `&` is not made for two |
| `Thread` | yes | yes | an id and what `join` waits on, which it takes by `&mut` |
| `Box<T>` | as `T` | as `T` | an `own ^mut T` is its `T` (§22.2) |
| `Rc<T>`, `Weak<T>` | no; in parallel code where `T: Send + Share` | no; in parallel code where `T: Share` | the count is plain unless parallel code reaches it (§22.4), and T-1163 |
| `List`, `Deque`, `HashMap`, `HashSet` | elements `Send` | elements `Share` | what they hold, through `std`'s raw pointers |
| `String` | yes | yes | bytes, changed only through `&mut` |
| `TypeMap` | no | no | it holds boxes of any type, which it does not know |
| iterators of the containers | as the `&` or `&mut` they hold | same | `&T` crosses where `T: Share`, `&mut T` where `T: Send` |
| `Filter`, `Map` and the like | no | no | they hold a `view fn`, which says nothing of what it captured (T-1162) |
| `File`, `Directory` entries | yes | yes | a handle the system locks itself; changed only through `&mut` |
| `Formatter` | no | no | it points at the buffer it writes |
| `ScopePool` and the heap's blocks | no | no | raw pointers into one thread's regions |
| `Log`, `Random`, `Time`, `Process` | yes | yes | they hold nothing. The log's sink is a plain `fn` behind a lock, which says no `#[main_thread]`; `Random`'s state is each thread's own |

Tried: a guard read by two calls of a `parallel` block, by a pass, through a function that takes `&MutexGuard`, through a
struct that holds one by `&`, captured by a closure; `get()`'s `&T` read by two; a guard moved into a call and lent as
`&mut` to one; a guard given to `spawn` and sent through a channel (refused before, since it is a view); `Mutex<Rc<T>>`;
a guard of a guard's value; a `Receiver` in an `Rc`, a `Box`, a `List` and an `Once`; and a counter in C, twenty million
times, which lost about half before.

Tests: `tests/errors/mutex_guard_crosses`, `tests/run/guards_read_at_once`.
