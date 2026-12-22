---
id: D-0187
title: A reference to a thread-local static does not go to another thread
status: decided
---

**Decided by the user, 2026-12-22.** Raised by the audit of that day, [LANG-10](../audit-2026-12-22.md#lang-10). Built by T-0800, which writes it into the spec and §21; until then the compiler does what it did.

Naming a `#[thread_local]` static gives each thread its own copy, but a reference to one points at the
copy of the thread that took it, which goes on writing it by name.

**A reference to a `#[thread_local]` static, or to anything inside one, is refused** as an argument of
a call in `parallel`, as what a `parallel for` pass captures, and as an argument of `spawn`. The help
says to copy the value into a local first and lend that.
