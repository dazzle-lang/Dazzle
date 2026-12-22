---
id: T-0875
title: Handles in the ties fuzzer and the aliasing matrix
milestone: none
status: open
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-04](../audit-2026-12-22.md#test-04), which says what to cover.

Related: T-0786 (AUD-03).

## Where the code is

As of `7667dfba`:

- `tools/fuzz_ties.py`
- `crates/dz_driver/tests/aliasing.rs`
