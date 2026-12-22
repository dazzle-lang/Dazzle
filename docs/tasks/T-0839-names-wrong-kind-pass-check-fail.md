---
id: T-0839
title: Names of the wrong kind pass the check and fail in the build
milestone: M3
status: open
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-46](../audit-2026-12-22.md#aud-46): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0814 (AUD-31).

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/check/paths.rs`, about line 87
- `crates/dz_check/src/lib.rs`, about line 4156
