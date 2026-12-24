---
id: D-0182
title: Calling a function value through a reference
status: decided
---

**Decided by the user, 2026-12-24: spec §5.4.** Raised by the audit of 2026-12-22,
[LANG-05](../audit-2026-12-22.md#lang-05). Built by T-1030.

**A function value is called through a reference to it as it is by itself**: `handlers[0](x)` on a
`List<fn(i32)>`, `for &f in handlers { f(x) }`, `if let &f = m.get(&k) { f(x) }`. They were `DZ0503`,
"`&fn(i32)` is not callable", while an array's element and a struct's field worked.

A function value is plain data, so it is read out of the reference as a number is beside an operator,
and nothing else could be meant.
