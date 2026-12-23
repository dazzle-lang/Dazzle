---
id: T-0833
title: Memory shared with parallel code ignores alignments above 16
milestone: M22
status: open
kind: bug
area: memory
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-34](../audit-2026-12-22.md#aud-34): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `shared_arena.dz`
