---
id: T-0890
title: Gaps in the collections: `Deque`, `Eq` on maps and sets, `BinaryHeap`, `HashSet`, `join`, `Format`
milestone: M12
status: open
kind: feature
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 7.

**Gaps in the collections.** `Deque` has no `get`, `for &mut`, `Eq`, `retain`, `truncate`, `contains` or `extend`. `HashMap`, `HashSet`, `Deque` and `SlotMap` are not `Eq`, while `List` is. `BinaryHeap` cannot be looped over. `HashSet` has no union or intersection, while `BitSet` has. `join` does not work on `List<&str>`. `Path` and `Duration` are not `Format`.

Built 2026-12-28 (r513): `Deque`'s `get`, `get_mut`, `for &mut`, `Eq`, `retain`, `truncate`, `contains` and `index_of`; `HashSet`'s `Eq`, `union_with`, `intersect_with`, `difference_with` and `is_subset_of`; `join` on a `List<&str>` (T-1386). `tests/run/collections_compared_and_changed`, clean under AddressSanitizer.

Built 2026-12-28 (r517): `Eq` on `HashMap`, a loop over a `BinaryHeap`, and `Format` for `Path`.

Left, each for a reason:

- `Format` for `Duration`: how one is written is a choice. Recommended: as Rust does, the largest unit that is not zero with what
  follows after a point, `1.5s`, `16.6ms`, `250us`, `{:.2}` saying how many digits.
- `Eq` on `SlotMap`: whether two are equal when they hold the same values, or the same values under the same keys.
- `Deque`'s `extend`: the trait `Extend` has `insert_slice_at` and `fill` in it, which a `Deque` has not.
