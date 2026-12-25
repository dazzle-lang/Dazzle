---
id: T-1163
title: An Rc given by value to parallel code needs a value that is Share
milestone: M19
status: done
kind: bug
area: threads
filed: 2026-12-24
---

An `Rc<T>` given by value, or lent as `&mut`, to parallel code asked only that `T` is `Send`. The thread given it may clone the
handle and keep the clone, or the one that gave it did, so both read one `T`: two threads took from one `Receiver<i32>` at
once. An `Arc` asks for both in Rust, for this reason. Found while looking at the threads audit's CT-07.

## Where the code is

| What | Where |
|---|---|
| a handle's answer in parallel code | `named_crosses` in `crates/dz_check/src/threads.rs`, the first lines |
| what the error says | `crossing_blocker` and `describe_blocker` there: `Blocker::cloned` |

**Done** (2026-12-25). Given or lent as `&mut`, an `Rc<T>` or a `Weak<T>` asks that `T` is `Send` and `Share`; lent as `&`, `Share`, as
before. So does anything that holds one, a `List<Rc<T>>` and the elements of a `parallel for`.

Tried: a clone given beside the one kept; two clones given to two calls; `&mut` of a handle, of a list of them, of a struct
with one in a union's payload; `parallel for &mut r in all`; a `Weak`; an `Rc<Rc<T>>`; an `Rc` of a struct with a `Mutex<Receiver>`
(allowed: a lock is `Share`); an `Rc<Mesh>` of plain data (allowed); `spawn`, which takes none; a channel's, which takes none.

Test: `tests/errors/parallel_rc_only_send`; what stays right is `tests/run/`'s `parallel_rc*` programs.
