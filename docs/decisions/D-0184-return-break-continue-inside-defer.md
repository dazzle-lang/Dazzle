---
id: D-0184
title: `return`, `break` and `continue` inside `defer`
status: decided
---

**Decided by the user, 2026-12-23: spec §10.5.** Raised by the audit of 2026-12-22, [LANG-07](../audit-2026-12-22.md#lang-07). Built by T-0933.

`fn f() -> i32 { defer { return 5 }  return 1 }` returned 5: the `defer` replaced the function's result. A `break` in a `defer` ended the loop from code that ran while leaving it, and `or return` was accepted there too.

**None of them may leave a `defer`** (`DZ0931`), as the audit suggested and as Swift has it: such code
is nearly always a mistake. That is any `return`, bare `or return` included, and a `break` or
`continue` of a loop around the `defer`. A loop wholly inside it is left as any other, and a closure
in it returns, since neither leaves the `defer`.
