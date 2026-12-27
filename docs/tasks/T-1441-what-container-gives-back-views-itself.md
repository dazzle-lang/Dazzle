---
id: T-1441
title: What a container gives back is refused as a view of the container once it is cleared
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

Since both reference checks decide (T-1434), `dz check` refused right programs as `DZ0413`: a `&i32` that `remove` takes out of a `HashMap<i32, &i32>`, a `(&i32, i32)` popped off a `List`, a `&str` that `indexed()` reads
out of a `HashSet`, once the container was cleared. The battery of T-1421 found 236, none of which reads freed memory. The new check looked for what the result views in all the memory of the container, and took what is of the same
type: a map's keys for a `&i32`, its control bytes for a `&str`.

## The rules

- **A body that has a `V` only where it was given one gives that one back**, with the views it came in with, so none of them is of memory that its container has (`Walk::is_beside`).
- **It has a `V` from elsewhere** where a function value, a method of a bound (`As<V>`) or a `virtual` one that it can reach returns or fills one, where a type keeps one with no field that says so, or where it is of no `V` at all
  (`Walk::has_no_other`). There all of the container is still taken. A body is held to the same question as its caller is told by, so what it gives of its container's own memory is `DZ0414` in the body.
- **A `&` of a view is the view** (T-0449), so a `&V` that `get` gives, where `V` is a `&str`, is the `V`.
- **An `I::Item` comes from the methods of `I` alone**, so it is asked of the type that `I` is at the call, as that is declared: `Indexed<HashMapKeys<K, V>>` gives a `&K` (`Walk::spelled_out`).

## What it says now

`tools/fuzz_std_views.py`, 32185 programs over 129 methods: of the 3387 right ones that read what was never the container's, the new check refuses none, and refused 236. `dz check` refuses 769 and refused 1005, all of them
today's check's own, as before T-1434. Of the 15716 bad ones neither accepts any that reads freed memory. It also accepts a method that gives a `K` made by its function, which it refused in the body.

A first version took an `I::Item` itself for one that was given, and accepted what `Indexed` gives of an iterator whose function makes its items. No corpus and no program of the battery said so, for no iterator of `std` is one;
`tests/steps/made_of_what_a_container_owns.dz` has eleven such programs.

**The first version refused a right body** where a type parameter of which nothing is given makes the `V`: `S::make(…)`, with `S: Make<V>` (found by the coordinator of T-1394, put right with T-1436). The bounds of every type
parameter in scope are asked now, the function's and its type's.

## Where the code is

| What | Where |
|---|---|
| what a body may make a `T` of | `crates/dz_flow/src/steps/ties/handed.rs` |
| what a result may view | `crates/dz_flow/src/steps/ties/calls.rs`, `Walk::result`; `clauses.rs`, `Walk::views_from` |
| its tests | `tests/steps/good_handed_back_by_a_container.dz`, `made_of_what_a_container_owns.dz` |
