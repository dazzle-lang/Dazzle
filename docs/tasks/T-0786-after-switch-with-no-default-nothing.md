---
id: T-0786
title: After a `switch` with no `default`, the "nothing matched" path is ignored
milestone: M5
status: open
kind: bug
area: flow
---

From the audit of 2026-12-22, [AUD-03](../audit-2026-12-22.md#aud-03): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/lib.rs`, about line 1193
- `crates/dz_flow/src/ties/body.rs`, about line 6655
