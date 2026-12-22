---
id: T-0795
title: What a `drop` frees through a handle is not counted where values are dropped
milestone: M5
status: open
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-12](../audit-2026-12-22.md#aud-12): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `tools/fuzz_ties.py`
