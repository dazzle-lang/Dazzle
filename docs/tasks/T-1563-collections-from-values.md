---
id: T-1563
title: A `List`, a map or a set made with its first values
milestone: M12
status: open
kind: feature
area: stdlib
filed: 2026-12-29
---

D-0278: `List([1, 2, 3])` and the others by a constructor, and `let xs: List<i32> = [1, 2, 3]`, `let m: HashMap<&str, i32> = ["a": 1]` by the type asked for.

Tried on 2026-12-29 on a type of the program's own: a constructor taking `items: &[]T` beside `capacity: usize = 0` is told apart by what it is given, for numbers and for `String`s, with no change to the language. To settle in the
work: values that move, `[a, b]` of something that is no `Clone`, which a slice cannot give away; a map's key given twice; what a literal of a map says where no map is asked for.

`List([1, 2, 3])` gives two errors today, DZ0534 and DZ0501.

## Where the code is

| What | Where |
|---|---|
| The collections | `crates/dz_project/src/std/collections/list.dz`, `hash_map.dz`, `hash_set.dz`, `deque.dz`, `binary_heap.dz` |
| Which constructor a call reaches | §7.2 of the spec, `crates/dz_check/src/check/calls.rs` |
