---
id: T-0799
title: Statics are dropped at exit while other threads still use them
milestone: M19
status: open
kind: bug
area: concurrency
---

From the audit of 2026-12-22, [AUD-16](../audit-2026-12-22.md#aud-16): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**The rule is settled**: D-0186 (2026-12-22).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lib.rs`, about line 611
