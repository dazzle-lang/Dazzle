---
id: T-0793
title: A function value that was never set is null, and calling it crashes
milestone: M3
status: open
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-10](../audit-2026-12-22.md#aud-10): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**The rule is settled**: D-0180 (2026-12-22).

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/lib.rs`, about line 1152
