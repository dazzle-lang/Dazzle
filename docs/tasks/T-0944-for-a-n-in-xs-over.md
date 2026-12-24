---
id: T-0944
title: `for a, n in xs` over an owned array of tuples drops what is moved out twice
milestone: M22
status: done
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A3: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

## Where the code is

| What | Where |
|---|---|
| what a loop takes, and how it binds it | `crates/dz_check/src/check/for_loop.rs`, `for_stmt` |
| a pass's bindings in C | `crates/dz_c/src/lower.rs`, `bind_pass` |

**Done** (2026-12-23), as spec §10.4 and §6.4 have it: such a loop consumes the array. It was
marked as a loop that only reads it, so the array was dropped after it as well, and could be used.
Each part is moved out into its own name, in a `parallel for` too, one left out as `_` is
dropped as its pass begins, and one left by a `break` with the array.

What such a loop leaves in the array still has its `drop` run on it, as after one that names the
whole element: that is T-0952.
