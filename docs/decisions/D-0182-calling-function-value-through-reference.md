---
id: D-0182
title: Calling a function value through a reference
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-05](../audit-2026-12-22.md#lang-05).

`handlers[0](x)` on a `List<fn(i32)>`, `for &f in handlers { f(x) }` and `if let &f = m.get(&k) { f(x) }` are DZ0503, "`&fn(i32)` is not callable". Arrays and struct fields work.

**The audit suggests: allow it.** A function value is plain data, and nothing else could be meant.
