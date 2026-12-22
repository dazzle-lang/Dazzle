---
id: D-0180
title: A function value must be given
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-03](../audit-2026-12-22.md#lang-03). T-0793 waits for it.

See T-0793 (AUD-10). §5.4 already says that a function value is never null, but a field left out gets null.

**The audit suggests: enforce it**, as references do. `(fn())?` says "may be missing". It breaks programs that leave such a field out, but each of those crashes today if the field is ever called.
