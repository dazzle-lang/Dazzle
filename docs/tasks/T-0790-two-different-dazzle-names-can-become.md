---
id: T-0790
title: Two different Dazzle names can become one C name, and one function replaces the other
milestone: M4
status: open
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-07](../audit-2026-12-22.md#aud-07): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/types.rs`, about line 666
- `crates/dz_c/src/lib.rs`
