---
id: T-0864
title: C warnings from generated code
milestone: M4
status: open
kind: bug
area: codegen
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-52](../audit-2026-12-22.md#aud-52): **low**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0874 (TEST-03).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/glue.rs`, about line 1455
- `random.dz`, about line 30
- `scope_arena.dz`, about line 329
