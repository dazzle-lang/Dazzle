---
id: T-0784
title: Values taken out of a local outlive the region they were built in
milestone: M22
status: open
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-01](../audit-2026-12-22.md#aud-01): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0872 (TEST-01).

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/placement.rs`
- `crates/dz_flow/src/ties/body.rs`
