---
id: T-1148
title: A for over a map's values may push to the lists it gives
milestone: M22
status: open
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

`values_mut` gives a view struct `in self@*`, so the loop's name is somewhere under `m`, and growing it ends all of `m`,
the iterator with it. Growing what one item owns moves no item. For an iterator whose `Item` is a `&mut` of its own type
parameter, the iterator cannot hold a view into what an item owns, since it knows nothing of the item's type, so such a kill
need not end the iterator. The name itself must stay "somewhere under `m`" for every other view: an iterator over a struct
of several containers may give items of any of them.

## Where the code is

| What | Where |
|---|---|
| the iterator's views, and each name's | `StmtKind::For` in `crates/dz_flow/src/ties/body/stmts.rs` |
| what a kill ends | `kill` in `crates/dz_flow/src/ties/body/kills.rs` |
| the ties | `values_mut`, `iter_mut` in `crates/dz_project/src/std/collections/hash_map.dz` |
