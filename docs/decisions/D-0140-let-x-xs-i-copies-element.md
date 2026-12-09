---
id: D-0140
title: let x = xs[i] copies the element, as over an array
status: decided
---

**Decided, 2026-11-30, by the user: spec §11.2, r181.** From
[T-0213](../tasks/T-0213-let-x-list-i-binds-reference.md), met again growing the roguelike
(T-0138, T-0327): `let x = xs[i]` on a `List` bound a reference to the element, the same
line over an array a copy.

**Decided.** A `let` with no type whose value is an element read by indexing a type with
`Index` or `IndexMut` takes the element's value:

- plain data is copied, as `let x: T = xs[i]` already copied it, and as C++'s `auto x = v[0]`
  and Rust's `let x = v[0]` of a `Copy` element do;
- a reference is written: `let r = &xs[i]`, `let r = &mut xs[i]` to change the element;
- an element that is not plain data is not copied by a binding, `DZ0403` as a `for`'s is,
  whose fix writes `&`; `.clone()` copies it. This is Rust's rule too, where `let s = v[0]`
  of a `String` is "cannot move out of index".

The user asked how Rust has it, and chose this, option 1 of the task, with the error for an
element that is not plain data over binding a reference for it.

**Why.** One spelling, one meaning: the line meant a copy over an array and a reference over
a `List`, and the reference was the surprising one. `BitSet::insert` once read its own new
word for the old one through it.

**What it changes.** A program that wrote through such a binding with no `mut`, `was = 3`
or `e.hp -= 1`, is now an error (`DZ0507`) rather than a silent change, and one that bound a
`String` element is `DZ0403`. Four places in the repository did either, each now writing
`&mut xs[i]`. A binding written `let mut x = xs[i]` and then changed changes a copy now;
none in the repository relied on the old meaning.

**Extended, 2026-12-09, by the user: spec §10.1, §11.2, r232.** From
[T-0493](../tasks/T-0493-if-expression-joining-list-element-with.md): `let s = if k { xs[0] }
else { 4 }` on a `List` was refused, since the arm `xs[0]` was a `&T` that no literal joins,
and `if k { xs[0] } else { xs[1] }` bound a reference where over an array it copied. An `if`
or `switch` arm, or a block, whose value is an element read through `Index` and that nothing
gives a type now takes the element's value by the same rule: plain data copied, anything else
`DZ0403`. The user chose this over keeping the reference with a clearer error.

**Not chosen.** Keeping the reference with a warning (option 2), and making arrays bind a
reference too (option 3).
