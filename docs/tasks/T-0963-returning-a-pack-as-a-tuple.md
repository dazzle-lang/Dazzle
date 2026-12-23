---
id: T-0963
title: Returning a pack as a tuple under a home clause is refused
milestone: M22
status: done
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A17: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

## Where the code is

| What | Where |
|---|---|
| which parameters are views of the caller's | `crates/dz_flow/src/ties/body.rs`, `analyse_assuming`, `tuple_of_views` |

**Done** (2026-12-23): a tuple parameter counted as a tuple of views when it held a type parameter,
since that may be given a view. A plain `T` may not (T-0212), only a `view T`, so the pack's tuple
is a value and `return xs` moves it. `(T, i32)` was refused the same way, and is accepted.
