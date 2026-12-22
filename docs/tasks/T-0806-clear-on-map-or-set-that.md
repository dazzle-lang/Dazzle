---
id: T-0806
title: `clear()` on a map or set that never held anything crashes
milestone: M12
status: open
kind: bug
area: stdlib
---

From the audit of 2026-12-22, [AUD-23](../audit-2026-12-22.md#aud-23): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `hash_map.dz`, about line 203
