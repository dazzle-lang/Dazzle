---
id: D-0190
title: `ParallelIterate::part` is an `unsafe fn`
status: decided
---

**Decided by the user, 2026-12-22.** Raised by the audit of that day, [LANG-13](../audit-2026-12-22.md#lang-13). Built by T-0803, which writes it into the spec and §21; until then the compiler does what it did.

`part` cuts an iterator into the pieces a `parallel for` gives its threads. Any safe code could call
it, with bounds past the end, or twice for one element.

**`part` is an `unsafe fn` in the trait**, whose callers uphold that the pieces are within the length
and do not overlap. An iterator made of another calls that one's `part`, so handing one element of a
list out twice takes `unsafe` somewhere. No `unsafe trait` is added.

**`std`'s own check their bounds as well**, `SliceIterMut` as `SliceIter` does, and panic.
