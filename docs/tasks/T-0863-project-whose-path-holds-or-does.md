---
id: T-0863
title: A project whose path holds `[`, `]`, `?` or `*` does not load
milestone: M2
status: open
kind: bug
area: project
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-86](../audit-2026-12-22.md#aud-86): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_project/src/lib.rs`, about line 2614
