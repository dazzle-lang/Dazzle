---
id: T-0850
title: An interrupted build can leave new output that looks old
milestone: none
status: open
kind: bug
area: build
---

From the audit of 2026-12-22, [AUD-66](../audit-2026-12-22.md#aud-66): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/cbuild.rs`, about line 606
