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
