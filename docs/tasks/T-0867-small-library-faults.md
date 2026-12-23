---
id: T-0867
title: Small library faults
milestone: M12
status: open
kind: bug
area: stdlib
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-57](../audit-2026-12-22.md#aud-57): **low**, ran, or read where marked. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `shared_arena.dz`, about line 60
