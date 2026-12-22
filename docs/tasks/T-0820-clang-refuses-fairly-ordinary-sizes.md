---
id: T-0820
title: clang refuses fairly ordinary sizes
milestone: M4
status: open
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-43](../audit-2026-12-22.md#aud-43): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/tests/deep.rs`
- `crates/dz_c/src/ir.rs`, about line 345
