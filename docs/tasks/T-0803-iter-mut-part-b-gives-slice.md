---
id: T-0803
title: `iter_mut().part(a, b)` gives a slice of any length
milestone: M12
status: done
kind: bug
area: stdlib
---

From the audit of 2026-12-22, [AUD-20](../audit-2026-12-22.md#aud-20): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**The rule is settled**: D-0190 (2026-12-22).

## Where the code is

As of `7667dfba`:

- `std/collections/slice_iter_mut.dz`, about line 41

**Done** (2026-12-22, r317): by D-0190. `SliceIterMut::part` slices the checked way first, so a range past the end panics, as `SliceIter`'s did. `tests/errors/part_by_hand.dz`, `tests/run/hazards_panic_part`.
