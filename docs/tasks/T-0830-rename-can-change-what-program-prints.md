---
id: T-0830
title: A rename can change what a program prints
milestone: M9
status: done
kind: bug
area: tooling
---

From the audit of 2026-12-22, [AUD-78](../audit-2026-12-22.md#aud-78): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/query.rs`, about line 477
- `crates/dz/tests/query.rs`

**Done** (2026-12-22): after the trial check, the renamed thing's references are asked for again in the new text, and must be the places that were renamed, no more and no fewer (`ide::rename_changes_meaning`, `crates/dz_lsp/src/ide.rs`). One missing is a use that now means another thing; one extra is a use of another thing that now means this one. The errors are compared by code and line, not counted, so one mended does not hide one caused. The editor's rename does not ask yet: that is T-0829's, which gives the server this trial.
