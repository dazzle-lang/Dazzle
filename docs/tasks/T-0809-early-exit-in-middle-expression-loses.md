---
id: T-0809
title: An early exit in the middle of an expression loses values already moved in
milestone: M5
status: open
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-26](../audit-2026-12-22.md#aud-26): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0873 (TEST-02), T-0785 (AUD-02).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lower.rs`, about line 4756
