---
id: T-0846
title: On macOS and the web, waiting threads burn a core
milestone: M19
status: open
kind: bug
area: runtime
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-55](../audit-2026-12-22.md#aud-55): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/runtime.rs`, about line 2389
