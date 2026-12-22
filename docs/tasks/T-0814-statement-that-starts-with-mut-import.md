---
id: T-0814
title: A statement that starts with `mut`, `import` or `extern` is dropped without a word
milestone: M1
status: open
kind: bug
area: parser
---

From the audit of 2026-12-22, [AUD-31](../audit-2026-12-22.md#aud-31): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0839 (AUD-46).

## Where the code is

As of `7667dfba`:

- `crates/dz_parse/src/stmt.rs`, about line 113
