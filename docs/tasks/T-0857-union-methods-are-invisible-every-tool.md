---
id: T-0857
title: A union's methods are invisible to every tool
milestone: M9
status: open
kind: bug
area: lsp
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-80](../audit-2026-12-22.md#aud-80): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_lsp/src/ide.rs`, about line 256
- `crates/dz_lsp/tests/ide.rs`
- `crates/dz/tests/api.rs`
