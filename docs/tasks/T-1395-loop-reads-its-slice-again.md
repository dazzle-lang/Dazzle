---
id: T-1395
title: a loop over a slice reads it again on every pass
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-27
---

```dz
for x in xs { println!("{}", x); xs = other.as_slice(); other = List<i32>() }   // a use after free
for x in xs { println!("{}", x); xs = second }                                  // a mix of the two
```

A loop over a slice kept in a local, or in a field of one, read `xs` again on each pass. The ties check followed the slice the
loop began with, so the program was accepted.

## Why

`Expr::is_simple` says that a name or a field of one can be read twice and give the same value. It is so of a local that is
not `mut`, and of nothing else. Every place that relied on it with something of the program's in between was looked at:

| What was read again | Now |
|---|---|
| `for x in xs`, by reference, counted, of a field, through a `&mut` | a copy where the body may write it |
| `for i in r`, of a range in a variable, and its `indexed()` | the same |
| `for x in p^`, `p.cells` and `w.at.cells`, an array behind a pointer or a reference | the array that was there, where the pointer may be given another |
| `h.shape.area({ h = other; 1 })`, a trait object's table and its object | read before the arguments, where they may write it |
| `r.a.whole({ r = other; 0 })`, a reference or pointer a method is called through: a use after free, since the result is tied to the first | the same |
| `f(swap(&mut f))`, a function value | the same |
| `n.max(set(&mut n, 0))`, a method that is C's own operator or function | the same |
| `say(1).max(say(2))`, two calls | in the order written |
| `p[{ p = q; 0 }]`, a pointer | copied, as a slice was |
| `first[a..set(&mut a, 3)]`, a start | copied, where the end may write it |
| an array of a packed struct, through a pointer | the pointer is held |

Read once already, and tried: a loop over text, over a container or an iterator, `a..b` in the loop's head, `parallel for`,
a `switch` and an `if let`, the operands of an operator, a call's arguments, a literal's fields. The Cranelift backend
reads what `dz_c` lowered, so it has the same fix.

A local's own array is looped over where it is, and a pass reads the element as it is then. A method borrows its receiver, so
`s.find({ s = other; "a" })` reads `s` as it is at the call, and the result's tie says the same.

`for x in p.cells` of a `^Struct` was a C warning, a `const` pointer kept in one that is not. It is none now.

## The ties check

It took the loop to go over the first slice all along, so a kill of its memory in the body is `DZ0413` whatever `xs` is given. One was
accepted: over a slice behind a reference, `xs: &mut &[]T`, which the body itself had put there, `xs = list.as_slice(); for x in xs {
list.push(x) }`. The views stored in the parameter are followed now (`iterated_view`).

## What it costs

The C of `tests/bench_programs` is what it was but for one line of `roguelike_frames`, `q.progress.min(quest_target(q))`: an `i32` is
kept while a function of the program that is given `q` runs.

## Where the code is

| What | Where |
|---|---|
| whether what runs may write a place | `crates/dz_c/src/lower/rewritten.rs`, `given_another`, `found_elsewhere`, `receiver_written` |
| the loops | `crates/dz_c/src/lower/loops.rs`, `for_loop` |
| receivers | `crates/dz_c/src/lower/calls.rs`, `call`; `dyn_calls.rs`; `args.rs`, `before_args` |
| a pointer indexed, a start | `crates/dz_c/src/lower/places.rs`, `index`, `slice_range`, `settle` |
| what a loop's slice is taken to view | `crates/dz_flow/src/ties/body/elements.rs`, `iterated_view` |
| the tests | `tests/run/read_once`, `tests/errors/loop_over_a_slice_given_another.dz` |
