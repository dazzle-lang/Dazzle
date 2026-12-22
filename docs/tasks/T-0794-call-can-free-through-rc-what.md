---
id: T-0794
title: A call can free, through an `Rc`, what one of its own arguments views
milestone: M5
status: open
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-11](../audit-2026-12-22.md#aud-11): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**The rule is settled**: D-0185 (2026-12-22).

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/ties/body.rs`, about line 2034
- `crates/dz_driver/tests/aliasing.rs`
- `tools/fuzz_ties.py`
