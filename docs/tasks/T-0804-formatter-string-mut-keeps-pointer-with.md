---
id: T-0804
title: `Formatter::string(&mut s)` keeps a pointer with no tie
milestone: M12
status: open
kind: bug
area: stdlib
---

From the audit of 2026-12-22, [AUD-21](../audit-2026-12-22.md#aud-21): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `core/formatter.dz`, about line 86
- `formatter.dz`, about line 50
