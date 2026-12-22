---
id: T-0872
title: A fuzzer for memory placement
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-01](../audit-2026-12-22.md#test-01), which says what to cover.

**Done, 2026-12-22**: the script the audit used is `tools/fuzz_place.py`; `docs/testing.md` says how to run it. Run it after a fix to placement or to drops.

Related: T-0784 (AUD-01).

## Where the code is

As of `7667dfba`:

- `tools/fuzz_ties.py`
- `tools/fuzz_parallel.py`
