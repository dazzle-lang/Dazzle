---
id: D-0193
title: A constructor's type arguments from what is wanted
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-16](../audit-2026-12-22.md#lang-16).

`static LIST: List<Loud> = List()` and `xs = List()` need `List<Loud>()`. **The audit suggests: allow it where the type is written on the left.** It is only convenience, so last.
