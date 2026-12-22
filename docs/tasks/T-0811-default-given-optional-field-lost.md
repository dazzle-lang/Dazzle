---
id: T-0811
title: A default given to an optional field is lost
milestone: M8
status: open
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-28](../audit-2026-12-22.md#aud-28): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/lift.rs`, about line 48
- `crates/dz_c/src/lower.rs`, about line 8084
