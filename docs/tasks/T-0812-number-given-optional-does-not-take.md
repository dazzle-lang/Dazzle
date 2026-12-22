---
id: T-0812
title: A number given to an optional does not take its type
milestone: M8
status: open
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-29](../audit-2026-12-22.md#aud-29): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/check/literals.rs`, about line 267
