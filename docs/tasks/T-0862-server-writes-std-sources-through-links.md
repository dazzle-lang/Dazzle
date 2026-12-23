---
id: T-0862
title: The server writes `std`'s sources through links in the shared temporary folder
milestone: M9
status: open
kind: bug
area: lsp
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-85](../audit-2026-12-22.md#aud-85): **medium**, reproduced once. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_lsp/src/lib.rs`, about line 1124
