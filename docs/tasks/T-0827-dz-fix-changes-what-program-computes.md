---
id: T-0827
title: `dz fix` changes what a program computes
milestone: M3
status: open
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-75](../audit-2026-12-22.md#aud-75): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/check/trait_calls.rs`, about line 106
- `crates/dz/tests/fix.rs`
