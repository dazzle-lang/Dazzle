---
id: T-1320
title: A drop may free what a reference in its view struct refers to, unsaid
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found by the audit of references and views (RV-13). Safe code, accepted, that read freed memory:

```dz
view struct G { pub l: &mut List<i32> }
impl Drop for G { fn drop(&mut self) { l.reserve(1000) } }

let r = &l[0]
{ let _g = G{ l: &mut l } }
println!("{}", r)
```

The same body in a method was `DZ0415`. **Why.** What a `drop` ends of `self` was left out of the comparison whole, as the struct is
its own to end. What is behind a reference in one of its fields is not. So a method that ended something through an optional
`&mut`, a union or a `T` behind one was not held to its clause either: the type of the place it names owns nothing.

**What is refused** is now, as D-0270 has it for statics, a `drop` that kills anything through a field of `self` that is a reference:
what a method would have to say `kills` for. The error says to do it in a method.

**Refusing it where the value dies instead**, and only where a view may be alive there, was looked at, since an undo guard whose
`drop` truncates its list is ordinary code. It cannot be done with what a `drop` says today, which is nothing:

- The place that drops the guard would have to take every `drop` of a type with a `&mut` field to kill what the field refers to.
  Guards that only put a number back, or only read, are the common ones, and each would end every view of what it was lent.
- Where a value dies is often not where its type is known: a `List` of guards cleared, a `view T` a generic function drops, one
  given by value, whose callee can name nothing in it (`DZ0564`).
- Reading the `drop`'s body instead would be an effect that no signature says, which D-0142 decided against.

The way to it is a `kills` on a `drop`, counted wherever the value may die, as design question 1 (b) of the audit has it. That is the
owner's to decide.

**The programs that lose** are the view structs whose `drop` calls something with a `kills` through a `&mut` field, or assigns over what
one refers to that owns memory or is an optional or a union: an undo guard that calls `truncate`, `pop` or `clear` on a list it was
lent, one that pushes an entry as it ends, one that puts back a whole `String` or `List`, or `state.selected = none`. They were
accepted, and were right wherever nothing looked at the list then. What still compiles: writing numbers, elements of numbers and
plain structs through the field, `for &mut x in list`, reading and printing, and anything done to the struct's own fields. In the
repository it was four tests, each an edit guard that truncated; in the examples and the bench programs, none.

**What to write instead**: a method that says so, called by the program, `e.undo()` with `kills self@items`, and a `drop` that at most
reports that neither `undo` nor `commit` was called. `tests/run/drop_leaves_what_it_was_lent` has one.

A plain C struct lent to C, raylib's `GenMeshTangents(&mut mesh)`, is written and not freed, and asks for no clause.

## Where the code is

| What | Where |
|---|---|
| What a `drop` ends that is not its own | `ends_lent`, and `dropped` in `analyse_assuming`, `crates/dz_flow/src/ties/body.rs` |
| A path that ends at a `&mut` field names what it refers to | `ties`, `crates/dz_flow/src/ties.rs` |
| What C is lent and does not free | `owns_nothing` in `ties/body.rs`, asked in `invoke`, `ties/body/calls.rs` |
| The message | the `DZ0415` part of `crates/dz_flow/src/ties/report.rs` |
| Tests | `tests/errors/drop_kills_what_it_was_lent.dz`, `tests/run/drop_leaves_what_it_was_lent` |
