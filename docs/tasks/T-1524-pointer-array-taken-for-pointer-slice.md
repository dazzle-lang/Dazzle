---
id: T-1524
title: A pointer to an array is taken for a pointer to a slice
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

**What was wrong.** `let p: ^&[]i32 = r`, of an `r: &[3]i32`, was taken, and so was a `^[3]i32` for it: the C had a pointer to the
array where one to a slice was meant, with a warning of the C compiler's, and `p^.len` read the array's elements, 20418515043352579. A `&&[]i32`
may be had from a `&[3]i32`, for a slice is made there and referred to; the rule for that was asked for pointers too, which keep nothing.
Reading through the pointer takes `unsafe`, so no program without it was wrong.

**What was done.** That rule is a reference's alone, and only at its first level. A pointer refers to what is there as it is (T-1509),
and `DZ0501` says to make the slice first.

Found by reading the rule while asking `join` of every pair of 2,562 types, which found nothing wrong with it.

## Where the code is

| What | Where |
|---|---|
| What may be read through a reference or a pointer | `reads_as`, `assignable`, `crates/dz_hir/src/ty.rs` |
| Both asked of every pair of types | `crates/dz_hir/tests/joined.rs` |
| The program | `tests/errors/slice_through_a_pointer_to_an_array.dz` |
