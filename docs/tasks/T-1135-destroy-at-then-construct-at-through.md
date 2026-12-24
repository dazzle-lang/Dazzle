---
id: T-1135
title: `destroy(at)` then `construct(at, …)` through a `&mut T`
milestone: M22
status: open
kind: feature
area: checker
filed: 2026-12-24
---

Decided by the owner on 2026-12-24, from the leak fixes (T-1110). In `unsafe`, `destroy(at)` followed by `construct(at, …)` with `at: &mut T` is allowed: the place is empty between the two, and is whole again after. A way out between them, a `return`, a failure or the end, leaves the caller's value destroyed and is refused.
