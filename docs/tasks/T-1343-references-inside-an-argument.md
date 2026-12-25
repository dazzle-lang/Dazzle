---
id: T-1343
title: A reference inside an optional, tuple or array argument is followed by nothing
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

Found by the audit of references and views (RV-15, RV-21, RV-22, and T-1153 before it). Safe code, accepted, that read freed
memory:

```dz
fn go(g: (&mut List<i32>)?) { if let &mut x = g { x.reserve(1000) } }
fn show(h: (&i32, i32), l: &mut List<i32>) kills l { l.reserve(1000)  println!("{}", h.0) }
```

with `let r = &l[0]`, `go(&mut l)` and then `r`, or `show((&l[0], 1), &mut l)`. `W<T>` of a tuple, and `id<view T>` given one,
viewed nothing.

**Why.** Whether an argument stands for what it views was asked in nine places, by `points` (a reference, a slice, a text) or
`placed_as_view` (a view struct, a list of views). A tuple, an array or an optional that holds a reference is neither. One
question, `given_views`, is asked in all nine.

**What may be done through one** is as before: a body may read it, and write a number through it. What kills or keeps something
through it needs a clause, and none can name it yet (`kills g@items`, `sends v to g` of an optional, `t.0` of a tuple), so it is
`DZ0415` or `DZ0421`. Whether a clause should is on the list for the owner.

**Valid code that is now accepted.** `o[0].push(1)` twice, `o` a `List<&mut List<i32>>`, was refused: `sends v to self` was read as
"anywhere under `v`", so the first `push` ended the reference the list keeps. `List::push` knows nothing of its `T`, so it can only
keep the value itself (`kept_whole`).

## Where the code is

| What | Where |
|---|---|
| The question | `given_views`, `crates/dz_flow/src/ties.rs` |
| Parameters, and what a body may end of them | `may_grow`, the seeding, `taken`, `crates/dz_flow/src/ties/body.rs` |
| Arguments | the loop over parameters and the one over `kill_paths`, `crates/dz_flow/src/ties/body/calls.rs` |
| What a method with no bound on its `T` keeps | `kept_whole`, `hold_sent`, `crates/dz_flow/src/ties/body/parallel.rs` |
| The tests | `tests/errors/references_inside_arguments.dz`, `tests/run/references_beside_each_other` |

