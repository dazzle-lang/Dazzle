---
id: T-0818
title: A struct that holds itself by value crashes the compiler
milestone: M3
status: open
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-41](../audit-2026-12-22.md#aud-41): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/lib.rs`, about line 1227
