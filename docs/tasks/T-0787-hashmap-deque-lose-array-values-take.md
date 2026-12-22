---
id: T-0787
title: `HashMap` and `Deque` lose array values, and `take` on an array does not build
milestone: M6
status: open
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-04](../audit-2026-12-22.md#aud-04): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0874 (TEST-03).

## Where the code is

As of `7667dfba`:

- `hash_map.dz`, about line 431
- `deque.dz`, about line 219
- `replace.dz`, about line 11
- `crates/dz_c/src/lower.rs`, about line 5727
- `crates/dz_check/src/check/exprs.rs`
