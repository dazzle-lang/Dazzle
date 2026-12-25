---
id: T-1234
title: A `List`, `Deque` or `HashMap` of references moves what they refer to, not the references
milestone: M22
status: done
kind: bug
area: std
filed: 2026-12-25
---

**Critical.** Found while testing T-1230. `List<&i32>`'s `insert_at`, `remove_at`, `remove_range` and `append`, a `Deque<&i32>` that
grows and a `HashMap` with `&T` for its values that grows crashed, or read and wrote past what the
references refer to.

They move elements as bytes: `memmove(&mut m_data[at + n], &m_data[at], …)`. With `T` a reference, `&m_data[at]` is that reference, not
where the list keeps it, since there is no reference to a reference (§5.2). So the bytes copied were the numbers', over the
numbers. No test had a list of plain references and moved one; a `&str` is not one, and was right.

**Done** (2026-12-25): the addresses are counted in bytes, from `m_data as ^mut u8`. In the machine
code clang `-O2` makes of the nineteen bench programs, nothing changes but `grow_to` of a `HashMap` and of a `Deque`, by -1 to
+4 instructions of 80 to 240, run when one grows. It has not been timed: the machine was at full load.
The other uses of `&m_data[i]` in `std` want the reference, and are right.

Tests: `tests/run/list_of_references`, which crashed.

## Where the code is

| What | Where |
|---|---|
| the moves | `crates/dz_project/src/std/collections/list.dz` (`shift_up`, `shift_down`, `append`), `deque.dz` (`grow_to`), `hash_map.dz` (`resize`), `extend.dz` (`insert_slice_at`) |
