---
id: T-0801
title: `parallel for &mut e in refs` accepts a list that holds one reference twice
milestone: M19
status: done
kind: bug
area: concurrency
---

From the audit of 2026-12-22, [AUD-18](../audit-2026-12-22.md#aud-18): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/check/parallel_for.rs`
- `tools/fuzz_parallel.py`

**Done** (2026-12-22, r321): `parallel_held` in `crates/dz_check/src/check/parallel_for.rs`: an element behind the reference the loop is given, that is a view and is not `Share`. `tests/errors/parallel_for_elements_hold_mut.dz`. `tools/fuzz_parallel.py` has no case for it: it writes no container of references.
