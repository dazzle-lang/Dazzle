---
id: T-0881
title: Sizes at the edge
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-10](../audit-2026-12-22.md#test-10), which says what to cover.

Related: T-0788 (AUD-05).

**Done 2026-12-28.** `tests/run/capacity_overflow` asks every container and text for a negative count, for one that wraps and for the most a `usize` holds, and `tests/run/empty_containers` calls the methods of the ones that never allocated. A program of 38 such calls, each with seven sizes from `1 << 45` to the largest, was run too: each panics, at the line that asked.
