---
id: T-0883
title: What `docs/memory.md` promises
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-12](../audit-2026-12-22.md#test-12), which says what to cover.

**Closed** (2026-12-28).

- A stack that is full: `regions_run_past_the_end_of_their_stack` in `crates/dz/tests/run/memory.rs` builds `tests/run/region_stack_filled` with a stack of 4 MiB, and holds that it was full, that what it printed is right,
  that a region opened then works, and that the stack is used again after. The programs that `regions_run_without_their_stack` runs never fill one of 1 MiB, so none of them could show it.
- What is kept is counted in endings: the two lines of `region_stack` about its decay fail when the count is another. That it is never timed is so by construction.
- The sizes of a 32-bit target with virtual memory, a stack of 256 MiB: the rules are the same whatever the size, which the 4 MiB above shows. Nothing here builds for such a target, so its numbers are not measured. The web, which is 32-bit, reserves nothing and has its own row.
