---
id: T-0829
title: Renaming in the editor breaks programs
milestone: M9
status: open
kind: bug
area: lsp
---

From the audit of 2026-12-22, [AUD-77](../audit-2026-12-22.md#aud-77): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_lsp/src/ide.rs`
- `crates/dz_lsp/src/lib.rs`
