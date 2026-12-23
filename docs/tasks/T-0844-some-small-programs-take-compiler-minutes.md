---
id: T-0844
title: Some small programs take the compiler minutes or all memory
milestone: M6
status: open
kind: bug
area: generics
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-51](../audit-2026-12-22.md#aud-51): **medium**, helper ran, one case ran. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_mono/src/lib.rs`, about line 40
- `crates/dz_macro/src/lib.rs`, about line 32
- `crates/dz_check/src/check/generics.rs`, about line 64
- `crates/dz_macro/src/matcher.rs`, about line 320
