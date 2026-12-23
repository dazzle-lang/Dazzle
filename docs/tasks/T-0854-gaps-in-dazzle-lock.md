---
id: T-0854
title: Gaps in `dazzle.lock`
milestone: M16
status: open
kind: bug
area: packaging
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-70](../audit-2026-12-22.md#aud-70): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_project/src/fetch.rs`, about line 94
- `crates/dz/src/fresh.rs`, about line 267
