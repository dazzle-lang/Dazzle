---
id: T-0822
title: The installers delete everything in `bin` and `lib` under `DAZZLE_HOME`
milestone: none
status: open
kind: bug
area: packaging
---

From the audit of 2026-12-22, [AUD-59](../audit-2026-12-22.md#aud-59): **high**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `install/install.sh`, about line 100
- `install.ps1`, about line 43
