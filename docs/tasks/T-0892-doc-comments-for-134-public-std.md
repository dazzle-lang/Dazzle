---
id: T-0892
title: Doc comments for the 134 public `std` functions that have none
milestone: M12
status: done
kind: feature
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 9.

**Doc comments**: 134 of 429 public functions have none, mostly `len`, `is_empty`, `*_mut` and `Duration`'s.

**Done 2026-12-28.** Each has a line, and `every_public_function_says_what_it_does` (`crates/dz_project/tests/std_sources.rs`) holds
the next one to it.
