---
id: D-0136
title: A container may hold views, and is then a view itself
status: decided
revised: r178
revises: D-0093
---

**Revised since, by r178:** text is ordered, so a `List<&str>` sorts (§11.2). The rest is the decision as it was made; the spec is what the language is now.

**Decided: B of [T-0313](../tasks/T-0313-local-list-views.md), one `List` with a `view`
parameter** (r175, 2026-11-30, by the user, after a prototype). `List<&str>` is legal and
is a view: it lives in a local, a parameter or a result, never in a field, as an iterator
does. `List<i32>` is what it was. A second type for views (`Views<view T>`, T-0313's A) was
not wanted, nor two declarations under one name. Spec: §6.7, §8.1, §14.4. Revises D-0093
point 8 and r92's rule that a struct with a `view` parameter is a view struct.

**What it decides.**

1. **A plain struct may take a `view` parameter**, and is then a view exactly where that
   argument is a view and a field holds the parameter, through a pointer or another
   container: `List<&str>` is a view, `List<i32>` is not, and `Key<&str>`, which only
   names its `T`, is not either. A `view struct` stays a view whatever it is given.
2. **An implementation for a plain parameter does not apply where the argument is a
   view.** `impl<T: Clone> Extend<T> for List<T>` gives `List<i32>` an `extend` and not
   `List<&str>`; one that should apply writes `impl<view T>`, and its body is checked as if `T` were a
   view. So a container opts in by writing `view` on its declaration and on each
   implementation that holds for a view, and nothing else of it changes.
3. **A container of views holds what it is given**, as an array of views does (T-0275):
   whatever `push`, `insert` or another `sends v to self` hands it, and a kill of what any
   of it views ends the whole container. What is read or taken back out points where it
   did, into the text, not into the container: so `in self@home` on a result that is a view
   only through a `view` parameter says that, and it is the answer DZ0570 asks for.
4. **A function that hands a view to a container it was lent says so with `sends`**,
   `sends w to xs`: the caller's container views it from then on (`DZ0421` without). A view
   of the function's own local handed there is `DZ0413`, since it dies as the call returns.
5. **A container of views frees only its array when dropped**, and reads nothing it holds,
   so it may be made before the text it views (Rust's `may_dangle`).
6. **`Index::Output` and `IndexMut::Output` are `view type`s.** Only `List` and `Deque`
   implement them in `std`, and no generic code reads them.

`std`'s `List`, `Deque`, `HashMap` (both parameters), `HashSet` and `SlotMap` take a `view`
parameter, with their iterators and `Key`. `BinaryHeap`, `BitSet` and `Box` do not.

**Why.** Parsing is where every program meets "a view lives only where a reference does",
in its first hour: words split from a line wanted in a list to index, or counted in a map.
What the rule protects, no lifetime on any struct, is untouched by a container that never
leaves its scope.

**What it costs.** A list of views has no `extend` (`Extend` copies a slice in without a
`sends`), and, since text has no `Ord`, no `sort` either. `Eq`, `Hash`, `Clone`, `Search` and
`Sort` became `impl<view T>` in r176 (T-0322). A kill of what one element views ends the whole
container, never only that element. And a `view` parameter now says "may be a view" on a
plain struct as on a function, where it used to make the struct a view.

**How it was decided.** T-0313's options were a second type (A), `List<view T>` (B) and no
change (C, byte ranges). The user chose B, keeping the name `List`; a prototype on
2026-11-30 met three problems, each answered above (1, 2, 3), and one more (5). It also
found [T-0321](../tasks/T-0321-view-kept-from-for-over-iterator.md), a hole on `master`
unrelated to this decision.
