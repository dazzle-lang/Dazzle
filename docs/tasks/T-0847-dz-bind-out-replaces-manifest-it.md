---
id: T-0847
title: `dz bind --out` replaces a manifest it did not write
milestone: M7b
status: open
kind: bug
area: interop
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-63](../audit-2026-12-22.md#aud-63): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/bind.rs`, about line 1626
- `crates/dz/tests/bind.rs`
