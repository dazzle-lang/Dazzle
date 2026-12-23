---
id: T-0845
title: Reading a folder as text ends the program, and `/proc` files read as empty
milestone: M12
status: open
kind: bug
area: stdlib
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-54](../audit-2026-12-22.md#aud-54): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `std/io/file.dz`, about line 73
