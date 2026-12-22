---
id: T-0828
title: `dz fix` makes programs that compile stop compiling
milestone: M5
status: open
kind: bug
area: flow
---

From the audit of 2026-12-22, [AUD-76](../audit-2026-12-22.md#aud-76): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `tests/flow/clean.dz`
- `crates/dz_flow/src/lib.rs`, about line 344
