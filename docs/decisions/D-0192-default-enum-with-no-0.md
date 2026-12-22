---
id: D-0192
title: The default of an enum with no 0
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-15](../audit-2026-12-22.md#lang-15).

`enum E { A = 5  B = 6 }`, then `let e: E` holds 0, and a `switch` panics: "`0` is none of `E`'s variants". **The audit suggests: such an enum has no default**, so the `let` is an error. Taking the first variant would also do.
