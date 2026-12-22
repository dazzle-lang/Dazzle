---
id: T-0791
title: Two modules with the same name are merged silently
milestone: M16
status: open
kind: bug
area: project
---

From the audit of 2026-12-22, [AUD-08](../audit-2026-12-22.md#aud-08): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**The rule is settled**: D-0188 (2026-12-22).

## Where the code is

As of `7667dfba`:

- `crates/dz_project/src/lib.rs`, about line 2430
- `crates/dz_c/src/lib.rs`, about line 1333
