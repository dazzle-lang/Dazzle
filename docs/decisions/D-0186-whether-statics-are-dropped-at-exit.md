---
id: D-0186
title: Statics are dropped at exit only when no other thread is running
status: decided
---

**Decided by the user, 2026-12-22.** Raised by the audit of that day, [LANG-09](../audit-2026-12-22.md#lang-09). Built by T-0799, which writes it into the spec and §21; until then the compiler does what it did.

Revises T-0163's rule (§7.7, D-0094), which dropped every static at exit, whatever other threads did.
A detached thread still using one read freed memory.

**Statics are dropped when `main` returns, or the main thread exits, and no other thread the program
started is still running. Otherwise none is dropped**, and the system takes the memory back. The
order is T-0163's.

- **The workers behind `parallel` do not count**: they wait between blocks and hold nothing of the
  program's, and counting them would take the drops from every program that used `parallel`.
- `exit` called on another thread drops nothing, since the main thread is still there.
- **A program that leaves a thread running cannot rely on a static's drop**: whether it runs depends
  on whether the thread has ended. §7.7 says so, and to join the threads where a drop matters.
- A thread a C library started is not seen, as before: stop the library first.

**Built** in r326.

Never dropping statics, as Rust does, is simpler and the same every time, and was set aside: a static
that closes or saves something at the end would stop doing it.
