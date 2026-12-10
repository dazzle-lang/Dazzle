---
id: T-0534
title: A joined thread's stack guard is freed by join, with one system call a thread
milestone: M15
status: done
done: 2026-12-10
kind: feature
area: runtime
---

**Done (2026-12-10).** `short_threads` ran at 1.03x to 1.05x C++'s time, and in user space
Dazzle's half was the cheaper one (159 million cycles against 171) with fewer page faults.
The difference was each thread's stack guard (T-0393): on POSIX an alternate signal stack,
64 KiB from `malloc` and a `sigaltstack` call to install it, and at the thread's end a
second call to take it down before the memory was freed. A throwaway build without the two
calls ran 365 to 348 ms against C++'s 358; one with the `malloc` and without the calls ran
the same, so the calls were the whole cost, about 0.8 µs a thread.

Taking the guard down is needed only because the memory is freed next; a thread that ends
is rid of its alternate stack anyway. So a thread that `join` is already waiting for leaves
its guard up and `join` frees the memory after `pthread_join`, once the thread is gone. A
thread that ends before any `join`, or is detached, takes it down as it ends, as before:
nothing may free the memory while it is still a live thread's signal stack, and a detach
cannot wait. Which comes first is one atomic exchange on the handle, `state`: running,
joining, detached or ended; whichever side comes second frees the handle.

Measured: 200 threads made 401 `sigaltstack` calls and now make 201. The time gained was
about 1% with clang and gcc (370.5 to 366.5 ms, 369.0 to 366.7), 21 runs each, but with the
machine at a load of 20 to 34; dropping both calls had gained 4.5% on a quiet one, so this
one should be about 2%, and is to be confirmed at the next benchmark run.

It is safer as well as cheaper. A thread's thread-local statics are dropped by a key's
destructor after its function returns, and the guard used to be down by then, so an
overflow in such a drop was a bare `SIGSEGV`; a joined thread now keeps its guard to its
very end. Windows' guard is `SetThreadStackGuarantee`, with nothing to take down, and is
unchanged.

**Where the code is**

| Piece | Where |
|---|---|
| The handle and the handoff | `dz_thread_handle`, `dz_thread_main`, `dz_native_thread_join`, `dz_native_thread_detach` in `crates/dz_c/src/runtime.rs` |
| The guard | `dz_guard_stack`, `dz_unguard_stack`, `dz_guard_memory` (same file) |
| The four orders | the end of `tests/run/threads/src/main.dz` |
| An overflow in a thread-local's drop | `a_stack_overflow_is_a_panic`'s `thread_static_drop` in `crates/dz/tests/run.rs` |
