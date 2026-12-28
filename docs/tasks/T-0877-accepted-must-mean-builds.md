---
id: T-0877
title: "Accepted" must mean "builds"
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-06](../audit-2026-12-22.md#test-06), which says what to cover.

Related: T-0814 (AUD-31), T-0790 (AUD-07).

`tools/fuzz_mutate.py` (2026-12-28) holds the third for the programs of `tests/run` with a word or a line changed, with AddressSanitizer and a run of each. Left: the first two assertions, and a run in CI.

**Closed** (2026-12-28).

- A program told of no mistake whose tree holds an error node fails an assertion of every debug build, `Hir::first_error` in `crates/dz_driver/src/lib.rs`, so each program of each corpus is held to it.
- Two bodies that ask for one C name have been a mistake the compiler reports since T-0790 (`already` in `crates/dz_c/src/lib.rs`).
- CI runs `tools/fuzz_mutate.py` with seed 1, 300 programs, in the job of the sanitizers. Its last hand runs, 1,500 programs and 700 more with those that hold `unsafe`, found T-1509.
