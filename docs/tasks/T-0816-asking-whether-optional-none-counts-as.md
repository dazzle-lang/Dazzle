---
id: T-0816
title: Asking whether an optional is `none` counts as moving it
milestone: M5
status: open
kind: bug
area: flow
---

From the audit of 2026-12-22, [AUD-39](../audit-2026-12-22.md#aud-39): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/lib.rs`, about line 1029
