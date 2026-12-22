---
id: T-0785
title: A field moved out of a temporary is dropped twice
milestone: M5
status: open
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-02](../audit-2026-12-22.md#aud-02): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0873 (TEST-02).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lower.rs`, about line 5604
