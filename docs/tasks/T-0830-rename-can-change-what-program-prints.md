---
id: T-0830
title: A rename can change what a program prints
milestone: M9
status: open
kind: bug
area: tooling
---

From the audit of 2026-12-22, [AUD-78](../audit-2026-12-22.md#aud-78): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/query.rs`, about line 477
- `crates/dz/tests/query.rs`
