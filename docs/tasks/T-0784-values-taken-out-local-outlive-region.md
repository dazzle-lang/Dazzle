---
id: T-0784
title: Values taken out of a local outlive the region they were built in
milestone: M22
status: done
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-01](../audit-2026-12-22.md#aud-01): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0872 (TEST-01).

**Done** (2026-12-22): the region check follows what leaves a value whoever filled it.

- A local's regions hold everything in it, so a part handed back `in x@home` or handed on by a
  `sends` carries all of them. The one exception is a container of `std`'s made empty in the
  body, `List<String>()` (`Regions::empty`): what is in its region is its array, which no method
  of its own hands out, and its elements are where they were built, as before.
- Which locals a clause is about is read from the value the walk has for the argument or
  receiver, not from how it is written: through `let r = &mut x`, `for &mut e in xs`, `if let
  &mut v = b`, a `case`'s binding, `get_mut`'s result, or a method's `&mut`. One the walk lost
  track of may refer into any local.
- What a constructor of the program's own is lent `&mut` may be in the value it makes; its
  `self` is no input, so no clause can say so.

**The proposer is unchanged**, though the audit asked for that too. What it places and the check
refuses goes to the heap, which is right, and in the 251 programs of the corpus that check here there was none:
the snapshot of what goes to the heap has no line changed. Teaching it to give such a program a
region is worth doing when one that is slow without it turns up.

The audit's shapes and thirty more, 47 in all, are `tests/run/taken_from_regions`; 27 of the
first ones tried crashed or printed freed memory before. `tools/fuzz_place.py`, 60 programs of
12 functions with regions on: no wrong program but one leak that was there before, T-0895.

**Measured** with `bench_ab`: the generated C of all 16 programs is the same as before, so none was timed.
Not run on Windows; placement does not depend on the system.

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/placement.rs`
- `crates/dz_flow/src/ties/body.rs`
