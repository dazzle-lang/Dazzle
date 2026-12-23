---
id: T-0856
title: A program killed by a crash says nothing
milestone: M4
status: open
kind: bug
area: tooling
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-79](../audit-2026-12-22.md#aud-79): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/main.rs`, about line 1331
- `crates/dz/tests/run.rs`
