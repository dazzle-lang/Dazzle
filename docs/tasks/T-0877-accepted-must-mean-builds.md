---
id: T-0877
title: "Accepted" must mean "builds"
milestone: none
status: open
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-06](../audit-2026-12-22.md#test-06), which says what to cover.

Related: T-0814 (AUD-31), T-0790 (AUD-07).

`tools/fuzz_mutate.py` (2026-12-28) holds the third for the programs of `tests/run` with a word or a line changed, with AddressSanitizer and a run of each. Left: the first two assertions, and a run in CI.
