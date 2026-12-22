---
id: T-0876
title: Tests of threads: thread-local statics, one `&mut` twice, exits beside a detached thread
milestone: none
status: open
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-05](../audit-2026-12-22.md#test-05), which says what to cover.

Related: T-0799 (AUD-16).

## Where the code is

As of `7667dfba`:

- `tools/fuzz_parallel.py`
