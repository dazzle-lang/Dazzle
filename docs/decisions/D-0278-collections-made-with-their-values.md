---
id: D-0278
title: A collection made with its first values
status: decided
---

**Both ways: a constructor that takes them, and an array literal where the type is written** (the user's call, 2026-12-29; T-1563).

- `List([1, 2, 3])`, `HashSet(["red", "blue"])`, `HashMap([("sword", 10), ("bow", 7)])`, and the same for a `Deque` and a `BinaryHeap`. `List(16)` is still a capacity.
- `let xs: List<i32> = [1, 2, 3]` and `let prices: HashMap<&str, i32> = ["sword": 10, "bow": 7]`: a literal becomes the collection its place asks for, as a field, an argument or a `let` with a type does. With no
  type asked for, `[1, 2, 3]` is an array, as it is now.

A constructor takes a map's entries both ways, `HashMap(["sword": 10])` and `HashMap([("sword", 10)])`. The values move in one by one, so they need not be `Clone`, and a key given twice has the last. Only `std`'s five
collections: whether a program's own type may be written so is not decided.

Not chosen: `List::of([1, 2, 3])`, which the user does not like; a method of the array, `[1, 2, 3].to_list()`; a macro, `#list(1, 2, 3)`.
