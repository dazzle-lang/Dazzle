---
id: T-0851
title: Two builds of one project at once, or an edit during a build, can go wrong
milestone: none
status: open
kind: bug
area: build
---

From the audit of 2026-12-22, [AUD-67](../audit-2026-12-22.md#aud-67): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/tests/run.rs`, about line 3837
- `crates/dz_cppimport/src/disk.rs`, about line 105
