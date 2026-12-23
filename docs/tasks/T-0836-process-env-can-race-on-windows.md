---
id: T-0836
title: `Process::env` can race on Windows
milestone: M21
status: open
kind: bug
area: runtime
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-37](../audit-2026-12-22.md#aud-37): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/runtime.rs`, about line 2231
