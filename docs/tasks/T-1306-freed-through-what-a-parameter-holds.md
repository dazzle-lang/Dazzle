---
id: T-1306
title: A function frees what is behind the `&mut`s in its parameter and does not say so
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Safe code, accepted, that reads freed memory, found while T-1304 was built:

```dz
fn go(t: &[1]&mut List<i32>) { t[0].reserve(1000) }     // no `kills`, and the caller's `&l[0]` dangles
```

So for `&[]&mut List<i32>` (refused until 28c82a2c), `&List<&mut List<i32>>` indexed, `[1]&mut List<i32>` by value, each indexed or in a loop. Variations of
those found more: `&[1]&mut []List<i32>`, a tuple of `t[0]`, a closure over `t`, and a `List<&mut List<i32>>` by value or behind a `&mut`.

## Built

- What is ended through a parameter that lends a `&mut`, by a `&` or a slice, is `DZ0415`, as it is through a view taken by value. The parameter's own memory cannot be ended by it,
  so all that is ended is what a `&mut` refers to. Its help says to take what is changed as a `&mut` of its own, since no clause can name it (`DZ0564`).
- An element of an array taken by value that points is looked past, where the walk stopped at it.
- A `&mut` or a mutable slice read out of a parameter, `let y = t[0]`, is named by where it is kept.
- And the caller's side: a clause over elements that are references, `fn grow(ps: &mut []&mut List<i32>) kills ps[*]` or `kills ps[*]@items`, ends what they refer to in the caller, for
  an array of them, one in another, an optional and a slice of any. It ended the array's own bytes alone, and T-1304, which lets the loop in `grow`, let that program through.
- `t@items` names two things for a `List<&mut List<i32>>`: the list's memory, and that of the lists it refers to, as `t[0]` is what `t` was given. A call that kills it ends both,
  unless the callee sees each element as a `T`: a method of the list's type, `t.push(x)`, `t.clear()`, or a function of a `List<T>`.

## What is refused and need not be

A function given a `&mut List<&mut List<i32>>` that says `kills t@items` for the list's own memory alone, `t.reserve(9)`, ends the caller's references into the lists too. Telling the two
apart needs a clause to say `t[*]@items`, which would refuse the functions that say `t@items` for it now: the owner's call, if it is met in a program. Take a `&mut List<T>`.

So with an optional view struct: `fn over(o: &mut W?) kills o { o = none }` is taken to end what `o` viewed, as `if let &mut x = o { x.l.reserve(1000) }` does under the same clause. A plain
`w: &mut W` is told apart, `kills w` and `kills w.l@items`.

## Where the code is

| What | Where |
|---|---|
| which parameters | `lends_mutable`, `taken` in `analyse_assuming`, `ends_viewed`, in `crates/dz_flow/src/ties/body.rs` |
| what may be changed through a type | `holds_mutable_view` in `crates/dz_check/src/ties.rs` |
| what a call's clause ends behind a `&mut` | `ended_in_elements`, `sees_a_type_parameter` in `crates/dz_flow/src/ties/body/views.rs`, called by `invoke` in `calls.rs` |
| an element read | `passed` in `crates/dz_flow/src/ties/body/exprs.rs`, `viewed_at` in `stored.rs` |
| the help | `crates/dz_flow/src/ties/report.rs`, beside `taken_view` |
| the test | `tests/flow/ended_through_what_a_parameter_holds.dz` |
