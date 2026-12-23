---
id: T-0974
title: Diagnostics are written unbuffered
milestone: M22
status: done
kind: bug
area: tooling
filed: 2026-12-23
---

From the audit of 2026-12-23, B17: **low**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). Each diagnostic is put together in memory and written once. It was written a
piece at a time, thousands of writes for a few errors, which is slow and which another program's
output could cut into.

## Where the code is

| What | Where |
|---|---|
| diagnostics on standard error | `crates/dz_diag/src/lib.rs`, `emit_to_stderr` |

No test: what it changes is how many writes there are.
