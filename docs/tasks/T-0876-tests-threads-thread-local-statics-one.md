---
id: T-0876
title: Tests of threads: thread-local statics, one `&mut` twice, exits beside a detached thread
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-05](../audit-2026-12-22.md#test-05), which says what to cover.

Related: T-0799 (AUD-16).

## Where the code is

As of `7667dfba`:

- `tools/fuzz_parallel.py`

**Closed** (2026-12-28). `tests/errors/thread_local_lent.dz`, `parallel_for_elements_hold_mut.dz` and `parallel_for_or_return.dz` came with the fixes, and
`tests/run/exit_beside_a_thread` with that of the statics. What was left:

- `tools/fuzz_parallel.py` has three kinds of case more, a tenth of them each: a `#[thread_local]` static given to another thread beside a change to it, one `&mut` twice in a list,
  an array, a tuple or a view struct, and a pass that ends early. In 80 of each, the check refuses each of the first two that is a race, and takes a copy of the static and a thread's own;
  the 75 different programs it takes ran 8 times each with the right sums. CI runs seed 1, of 200 cases instead of 120, under ThreadSanitizer, which does not start in the container here.
- A program that ends beside a detached thread, `exit_beside_a_thread`, was run 300 times in debug and 300 in release, on Windows and on Linux: each ended as it should.
