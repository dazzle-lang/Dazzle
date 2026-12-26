---
id: T-1148
title: A for over a map's values may push to the lists it gives
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-25
---

Found while testing T-1143. Valid, common, and refused:

```dz
let mut m = HashMap<i32, List<i32>>()
m.insert(1, List<i32>())
for &mut l in m.values_mut() { l.push(1) }     // DZ0413: the loop goes on over memory its body killed: `m`
```

The same over pairs, `for _, &mut l in m`, over a `HashMap<K, String>`, structs that own something, a `SlotMap`'s pairs, and
the walk written by hand. Over a `List<List<i32>>` it is accepted. It has been so since the loops over iterators were followed;
the way round is `for k in keys { if let &mut l = m.get_mut(&k) { l.push(1) } }`.

`values_mut` gives a view struct `in self@*`, so the loop's name is somewhere under `m`, and growing it ended all of `m`, the iterator with it.

## What was done

A kill made through a loop's name leaves the loop's own iterator as it was, where what the loop walks is one thing: a slice, or an iterator
with a single field that refers to anything, and that thing lends no `&mut` of its own (`walks_one_thing`). The item is then in that thing, and what an item
owns cannot own what it is in. It is not asked what the item's type is, so a program's own iterators get it too.

An iterator with two such fields may refer to a list and to a list inside it, and one over a `List<&mut T>` gives items that may own
each other, so those loops are still ended. So is every other view under `m`, whose name says no more than "somewhere in there".

A loop within the loop, `for _, &mut g in m { for _, &mut l in g { l.push(1) } }`, leaves the outer one too, and `g`: `l` is in what `g` refers to.

Not covered: the walk written by hand, with `valid` and `get`, and an inner loop over a range, `g.list[..]`, where `g.list` does.

## Where the code is

| What | Where |
|---|---|
| the iterator's views, and each name's | `StmtKind::For` in `crates/dz_flow/src/ties/body/stmts.rs` |
| the rule | `walks_one_thing`, `walked_within`, `owners_of_the_killed` in `crates/dz_flow/src/ties/body/loops.rs` |
| what a kill ends | `kill` in `crates/dz_flow/src/ties/body/kills.rs` |
| the ties | `values_mut`, `iter_mut` in `crates/dz_project/src/std/collections/hash_map.dz` |
| the tests | `tests/run/map_values_that_grow`, `tests/errors/loop_over_a_map_whose_items_grow.dz` |
