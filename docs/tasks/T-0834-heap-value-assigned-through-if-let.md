---
id: T-0834
title: A heap value assigned through an `if let` alias can leak
milestone: M22
status: open
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-35](../audit-2026-12-22.md#aud-35): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/release.rs`
