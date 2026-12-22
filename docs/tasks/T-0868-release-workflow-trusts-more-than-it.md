---
id: T-0868
title: The release workflow trusts more than it needs to
milestone: none
status: open
kind: feature
area: packaging
---

From the audit of 2026-12-22, [AUD-72](../audit-2026-12-22.md#aud-72): **low**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `tools/release.py`, about line 112
