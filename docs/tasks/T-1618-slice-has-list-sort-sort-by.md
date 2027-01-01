---
id: T-1618
title: A slice has a list's sort, sort_by, swap and reverse, contains and index_of
milestone: none
status: done
kind: feature
area: std
filed: 2027-01-01
---

An array had no sort, nor had a part of a list: `a[..].sort()` was `DZ0520`. The list's own sort does it. `List::standing_on` gives a list whose
elements are the slice's, for the length of a call that only moves them about, and `let_go` forgets them, so nothing is copied, allocated or dropped.

| What | Where |
|---|---|
| `sort` | `crates/dz_project/src/std/collections/sort.dz`, `impl Sort for &mut []T` |
| `swap`, `reverse`, `sort_by` | `core/elements.dz`, `ElementsMut` |
| `contains`, `index_of` | `collections/search.dz` |
| `iter`, and so `map`, `filter` and `indexed` | `collections/slice_iter.dz`, `impl Iterable for &[]T` |

Test: `tests/run/slices_put_in_order`: parts of lists of nine lengths, so each way of sorting is taken; arrays; a field; elements that own memory; chains over slices.
`tests/errors/slice_chain_kept_past_its_list.dz`: a chain read after its list changed is refused.
`tests/errors/slice_put_in_order_under_a_view.dz`: what an element owned, or a union's payload, read after the elements moved.

`standing_on` is unsafe, so no check finds a clause that says too little in what uses it: the four say `kills self[*]`, what the check asks of `xs[0] = e`.

`tools/bench_ab.py` against the commit before T-1385: the C of all 16 programs is the same. `tools/fuzz_std_views.py` crosses the slice's new methods: no hole in 36,017 programs.

**Left.** On a parameter `xs: &mut []i32`, `xs.sort()` is `DZ0507`, as `xs.get_mut(0)` is: a method that takes `&mut self` wants the parameter itself `mut`.
`xs[..].sort()` works.
