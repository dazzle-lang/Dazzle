---
id: D-0184
title: `return`, `break` and `continue` inside `defer`
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-07](../audit-2026-12-22.md#lang-07).

`fn f() -> i32 { defer { return 5 }  return 1 }` returns 5: the `defer` replaces the function's result. A `break` in a `defer` ends the loop from code that runs while leaving it. `or return` is accepted there too.

**The audit suggests: refuse them all**, as Swift does. Such code is nearly always a mistake.
