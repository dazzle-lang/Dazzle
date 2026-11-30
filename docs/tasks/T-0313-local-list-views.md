---
id: T-0313
title: A local list of views
milestone: none
status: done
kind: design
area: language
---

**Done 2026-11-30, r175: B, decided by the user after a prototype**
([D-0136](../decisions/D-0136-container-may-hold-views-then-view.md)). `List`, `Deque`,
`HashMap`, `HashSet` and `SlotMap` take a `view` parameter, keeping their names; a second
type (`Views`) and two declarations under one name were not wanted. What the prototype found
is below, and "What deciding B would take" is what was then done, but for the rows under
"Left".

## Left

[T-0322](T-0322-containers-views-eq-clone-hash-push.md): `Eq`, `Clone` and `Hash` for a
container of views, and `push`'s `sends` held to its body for an owned `T`. A kill of what one
element views ends the whole container; finer would need it to know which element holds
what. And [T-0321](T-0321-view-kept-from-for-over-iterator.md), on `master` before this: a
view from a nested `for` is lost, in a list as anywhere.

A proposal from the review of 2026-11-29, for the user to decide.

**What it is.** A view lives only where a reference does (D-0093), so `List<&str>` is
refused (`DZ0517`). The first program written in the review split a line into words and
wanted them in a list to index; the roguelike's save reader walks its iterators by hand
for the same reason.

```dz
let mut parts = List<&str>()          // DZ0517 today
for part in line.split(" ") {
    parts.push(part)
}
switch parts[0] { … }
```

A fixed array, a tuple and an optional of views are already views themselves: they live in
a local, and a kill of what any part views ends the whole value (T-0275). The proposal is
the same rule for a growable list, and nothing more: a list of views is a view. It could
not be put in a field, returned past the text it views, or stored in another container.

**Why it matters.** Parsing is where every program meets this rule, in its first hour.
What the rule protects, no lifetime on any struct, is untouched by a list that never leaves
its scope.

**Why it is this way.** `List<T>`'s parameter is a plain `T`, which is never a view, so its
body is checked once with no view in it (D-0093, point 8). Whether a list can take a `view
T` was not looked into.

**What it would take.** A language change: a `D-NNNN`, a §21 row. The choices:

- **A. A second list in `std`**, `view struct Views<view T>`, with `push`, `len`, indexing
  and a `for`. No change to `List`. Whether a view struct may own the memory of its array
  and drop it needs checking against §6.7's rule for a view struct with a `drop`.
- **B. `List<view T>`**: one list, its body checked as if `T` were a view. Every method of
  `List` must then pass a `T` only to `view` parameters, which may refuse some of them.
- **C. No change**, and `std` hands back places instead: a `split` that gives byte ranges,
  kept in a `List<Range>` and cut from the text when a piece is wanted. No language change.

The review's lean: try A on the two programs above; fall back to C. It needs a prototype
before a decision, since nobody has checked that A can be written.

## The prototype of B (2026-11-30)

On the branch `list-of-views`. It answers "can B be written": yes, and
a `List<&str>` program checks, builds and runs with clang++ and g++.

**The three problems a first try met**, and what the prototype did about each:

1. *A struct with a `view` parameter is always a view* (r92), so `List<view T>` made
   `List<i32>` a view too, and `BinaryHeap`, `BitSet`, `SlotMap` and `TypeMap` could no
   longer hold one. **Changed:** a plain `struct` may take a `view` parameter, and is a view
   exactly when that argument is one (`view_by_args`). `List<i32>` is what it was;
   `List<&str>` lives only in a local. Two declarations under one name were weighed and
   not taken: one body, and any container can opt in.
2. *`view` spreads through what `List` touches.* `Drop`, `Index`, `IndexMut`, `Slice`,
   `SliceMut`, `Iterable` and `IterableMut` take `view T`; so do `SliceIter` and
   `SliceIterMut`; `Index::Output` and `IndexMut::Output` are `view type`s, which costs
   nothing else since only `List` and `Deque` implement them and no generic code reads
   them. **An implementation for a plain `T` applies only where the argument is no view**:
   `impl<T: Eq> Eq for List<T>` makes `List<i32>` comparable and not `List<&str>`, so
   `Clone`, `Eq`, `Hash`, `Send` and `Share` needed no change and a list of views has none
   of them.
3. *Where an element taken out points.* **`@home` on a result that is a view only through a
   `view` parameter** says its views point where they did in the input, which is what §6.7
   already says of `pop`'s element. The tie walk then follows a list of views as it does an
   array or tuple of them (T-0275): the list holds what every `sends v to x` hands it, a
   view read out by indexing or `pop` carries what the list holds, and a kill of anything it
   holds ends the whole list. A function that hands a view to a list it was lent says so
   with `sends w to xs` (`DZ0421` without), and the caller follows it.

**And one more:** a `List<&str>` dropped after its text died was refused at its drop,
since a view with a `drop` may read its views there. A list of views frees only its array,
so its drop reads nothing (Rust's `may_dangle`), and a `List<List<&str>>` the same.

**Tried, each as it should be:** words split into a list, indexed, iterated, `switch`ed on
and popped; refused when the text is changed or dropped and the list, a view copied out of
it, a popped view or a view taken in a `for` is used after; a popped view kept after the
list is cleared, accepted; a `List<&str>` field, refused; returning one with the text as an
input, accepted, and with a local `String`'s text, refused; a caller changing the text after
such a call, refused; `List<List<&str>>`; a generic `count<view T>(xs: &List<T>)`; `==` on
two lists of views, refused (no `Eq`); `List<i32>` in a field, cloned and compared,
unchanged. The roguelike, its sim and every example check as before.

**The suite** passes but for four tests that pin the rule B reverses: `List<&i32>` refused
(`a_reference_cannot_be_a_plain_type_argument`, `tests/errors/refused_type_reported_once_in_error.dz`),
the `check_typeerrors` snapshot (`List<&i32>`, `List<SliceIter<i32>>` and a plain struct
with a `view` parameter, all now accepted), and `dz api`'s listing, which prints
`List<view T>`.

**Found on the way, on `master` too:** [T-0321](T-0321-view-kept-from-for-over-iterator.md),
a view from a `for` over an iterator of the outer loop's variable surviving a kill. The
prototype inherits it: such a view pushed into a list is lost the same way.

### What deciding B would take

A `D-NNNN` and a §21 row for these language changes:

- D-0093 point 8 and r92 revised: a plain struct may take a `view` parameter and is a view
  exactly when given one; an implementation for a plain parameter does not apply to a view.
- `@home` on a result that is a view only through a `view` parameter, meaning its views
  point where they did.
- `Index::Output` and `IndexMut::Output` become `view type`s.
- `sends` names a view handed to a list of views, not only owned memory.

And the work the prototype left:

- The other containers: `Deque`, `HashMap`, `HashSet`, `SlotMap`, the same edits each.
- `Eq`, `Clone` and `Hash` for a list of views, if wanted: each needs `view T` and a body
  that holds for a view.
- The homes check takes `sends v to self` on `push` on trust for a `view T` (it no longer
  sees a view as sent memory); for an owned `T` it should still hold the body to it.
- The tests and snapshots above, `tests/flow` cases for each probe, a `typed`/`typeerrors`
  pair, and §6.7, §8 and §14.4.
- A kill of what one element views ends the whole list, as for an array. Finer would need
  the list to know which element holds what.

## Where the code is

| Piece | Where |
|---|---|
| A struct a view through its arguments: `view_by_args`, used by `placed_as_view` | `crates/dz_check/src/lib.rs` |
| A plain struct may take a `view` parameter (the `holder` error dropped for structs) | `crates/dz_check/src/lib.rs`, the generics pass (~3600) |
| An implementation for a plain parameter does not apply to a view | `impl_header` and `impl_applies` in `crates/dz_check/src/impls.rs` |
| `@home` on a result that is a view only through a `view` parameter; a list of views holds a view (`holds`) | `homes_and_sends` and `holds` in `crates/dz_check/src/ties.rs` |
| What a list of views holds: `hold`, `held_views`, `view_holders`, `is_view_holder`; the call site (`call_inner`, after `invoke`) and a view read out (`Deref`) | `crates/dz_flow/src/ties/body.rs` |
| Its drop reads nothing: `drop_reads_views` | `crates/dz_flow/src/ties/body.rs` |
| `DZ0421` for a view handed to a lent list; `DZ0422` not asked of a view | `crates/dz_flow/src/ties/report.rs` |
| `List<view T>`, its implementations, `iter`'s `in self@items` | `crates/dz_project/src/std/collections/list.dz` |
| `SliceIter<view T>`, `SliceIterMut<view T>`; `Index::Output` a `view type` | `slice_iter.dz`, `slice_iter_mut.dz`, `core/ops.dz` |
