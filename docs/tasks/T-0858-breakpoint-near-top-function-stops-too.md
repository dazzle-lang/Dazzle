---
id: T-0858
title: A breakpoint near the top of a function stops too early
milestone: M4
status: open
kind: bug
area: codegen
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-81](../audit-2026-12-22.md#aud-81): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lower.rs`, about line 1202
- `crates/dz/tests/gdb_printers.rs`
