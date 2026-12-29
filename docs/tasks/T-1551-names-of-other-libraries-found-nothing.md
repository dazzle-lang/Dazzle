---
id: T-1551
title: Names of other libraries, and a text for a String, had no help
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-29
---

Found with T-1550, by giving the compiler what somebody new to it writes. What was wrong:

- `m["a"]` on a `HashMap` said to implement `Index` for it, which nobody but `std` can, and then that an index must be an integer.
- `let s: String = "a"`, `let c: char = "a"` and `let ys: List<i32> = [1, 2]` said the two types and nothing else.
- `xs.add(3)`, `xs.push_back(3)`, `s.size()`, `m.contains_key(k)`, `sqrt(x)` and `exit(1)` found no method or no name, with no hint of `std`'s own.
- `exit` was "did you mean `Text`?", and `int` "did you mean `List`?": two letters of four were near enough.
- `P{ x = 1 }` was told to write `==`.
- `b.v` and `b.go()` of a `Box` said that a `Box` has none, and `b + 1` and `println!("{}", b)` to implement `Add` and `Format` for it: nothing said that what it holds is taken out first. Nor did `n + 1` of an `i32?`.
- `File::open("a.txt", …)` said `&Path` and `&str`, and `return 5` with no return type written "expected `void`".
- `!5` was "` `!` ` needs a `bool`", with the marks twice, and `0..List([1])` spoke of a `List<{unknown}>`.

Each now says what Dazzle writes. A guess at a name is never half of the name or more away, and two letters swapped are one mistake, not two.

Not done: a `List` still cannot be made of an array in one expression, which is a question of design.

## Where the code is

| What | Where |
|---|---|
| `std`'s names, and how a value is made | `crates/dz_check/src/check/habits.rs` |
| C's functions | `c_function` in `crates/dz_resolve/src/walk.rs` |
| "did you mean" | `closest` in `crates/dz_diag/src/lib.rs` |
| `P{ x = 1 }` | `parse_struct_lit_body` in `crates/dz_parse/src/expr.rs` |
| The test | `tests/errors/habit_names_and_types.dz` |
