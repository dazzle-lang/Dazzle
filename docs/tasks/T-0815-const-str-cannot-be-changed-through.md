---
id: T-0815
title: A `const &str` cannot be changed through a reference
milestone: M4
status: open
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-38](../audit-2026-12-22.md#aud-38): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0874 (TEST-03).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lower.rs`
