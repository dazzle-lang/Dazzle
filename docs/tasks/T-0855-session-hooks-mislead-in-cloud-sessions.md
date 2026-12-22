---
id: T-0855
title: The session hooks mislead in cloud sessions
milestone: none
status: open
kind: bug
area: tooling
---

From the audit of 2026-12-22, [AUD-71](../audit-2026-12-22.md#aud-71): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `tools/hooks/old_bugs.py`
- `tools/hooks/ci_status.py`
