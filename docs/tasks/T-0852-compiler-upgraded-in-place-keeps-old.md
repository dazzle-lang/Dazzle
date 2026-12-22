---
id: T-0852
title: A compiler upgraded in place keeps the old compiler's objects
milestone: none
status: open
kind: bug
area: build
---

From the audit of 2026-12-22, [AUD-68](../audit-2026-12-22.md#aud-68): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/cbuild.rs`, about line 554
