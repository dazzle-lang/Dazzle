---
id: T-0878
title: Mutated source
milestone: none
status: open
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-07](../audit-2026-12-22.md#test-07), which says what to cover.

Related: T-0826 (AUD-74).

`crates/dz_driver/tests/tolerant.rs` damages each program of `tests/run` for the editor, at words sampled over them all, and `tools/fuzz_mutate.py` (2026-12-28) for `dz check`. Left: the formatter, the comments and the server.
