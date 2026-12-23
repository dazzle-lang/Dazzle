---
id: T-0849
title: A web build is judged by `index.html` alone
milestone: M18
status: open
kind: bug
area: build
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-65](../audit-2026-12-22.md#aud-65): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/cbuild.rs`, about line 918
- `crates/dz/src/fresh.rs`, about line 144
