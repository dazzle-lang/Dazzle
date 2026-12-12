---
id: T-0614
title: sort_by with an order that is not strict reads past the list
milestone: none
status: done
kind: bug
area: stdlib
---

§14.4 says `xs.sort_by(before)` sorts "by any strict order", and never says what happens when
`before` is not one. `std`'s partition scans down from the right with no lower bound, and
relies on the pivot not being before itself to stop:

```dz
while unsafe { order.before(&m_data[lo], &m_data[j], f) } {
    j -= 1
}
```

An order written with `<=` says the pivot *is* before itself, so on a run of equal elements
`j` passes `lo`, wraps from 0 to `usize`'s largest value (§5.1), and reads `m_data[j]` inside
`unsafe`. That path runs for more than 16 elements that are larger than 32 bytes or cannot be
moved as bytes. Safe code reaches it:

```dz
// Enemy is 40 bytes; 20 enemies, all on layer 0
enemies.sort_by(fn(a, b) { return a.layer <= b.layer })
```

C++'s `std::sort` has undefined behaviour here; Rust's sort has always been memory-safe
whatever the comparison, and since 1.81 may panic on one that is not a total order.

**The fix:** bound the scan (`j > lo`, as `insertion_sort` already does), and check every other
scan in the sorts for the same assumption. §14.4 says that an order that is not strict gives
the elements in an unspecified order, never undefined behaviour. A run test sorts large and
non-relocatable elements with `<=`, an order that always answers `true`, and one that answers
at random.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `crates/dz_project/src/std/collections/list.dz`, `partition` | the unbounded `j` scan |
| `crates/dz_project/src/std/collections/list.dz`, `insertion_sort` | the bounded scan to copy |
| `docs/spec/14-memory-and-allocators.md`, §14.4 "sort" | the rule |
