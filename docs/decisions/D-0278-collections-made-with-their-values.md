---
id: D-0278
title: A collection made with its first values
status: decided
---

**Both ways: a constructor that takes them, and an array literal where the type is written** (the user's call, 2026-12-29; not built yet, T-1563).

- `List([1, 2, 3])`, `HashSet(["red", "blue"])`, `HashMap([("sword", 10), ("bow", 7)])`, and the same for a `Deque` and a `BinaryHeap`. `List(16)` is still a capacity.
- `let xs: List<i32> = [1, 2, 3]` and `let prices: HashMap<&str, i32> = ["sword": 10, "bow": 7]`: a literal becomes the collection its place asks for, as a field, an argument or a `let` with a type does. With no
  type asked for, `[1, 2, 3]` is an array, as it is now.

Not chosen: `List::of([1, 2, 3])`, which the user does not like; a method of the array, `[1, 2, 3].to_list()`; a macro, `#list(1, 2, 3)`.
