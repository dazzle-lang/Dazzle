---
id: T-0798
title: The default of a tuple, and of an array of `String`, is all zeros
milestone: M5
status: open
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-15](../audit-2026-12-22.md#aud-15): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/glue.rs`, about line 532
