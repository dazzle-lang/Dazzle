---
id: T-0875
title: Handles in the ties fuzzer and the aliasing matrix
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-04](../audit-2026-12-22.md#test-04), which says what to cover.

Related: T-0786 (AUD-03).

## Where the code is

As of `7667dfba`:

- `tools/fuzz_ties.py`
- `crates/dz_driver/tests/aliasing.rs`

**Closed** (2026-12-28), by a tool of its own, `tools/fuzz_handles.py`: 97 things that run the program's code with no call written, `eq`, `hash`, `cmp`, `clone`, `format`, an operator, an iterator, a closure and
every way a value is dropped, each of which writes a value through a `Weak`, beside eleven kinds of view of that value. All 1,067 are refused, and each is accepted without the operation. CI runs it.
Two handles to one value given to one call are in `crates/dz_driver/tests/aliasing.rs` since T-0276.
