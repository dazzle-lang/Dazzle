---
id: T-1345
title: A call may end what a list owns while a view struct beside it refers to the list
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

Found while closing T-1343. A function takes its arguments, and a method the fields of its view struct, as separate (spec §6.7,
D-0094), so `f(&l, &mut l)` is `DZ0420` where `f` ends what `l` owns. With the `&l` inside something it was accepted, and `f` read
freed memory:

```dz
view struct Source { pub from: &List<i32> }
fn copy(s: Source, to: &mut List<i32>) kills to@items { let x = &s.from[0]  to.reserve(1000)  to.push(x) }
copy(Source{ from: &l }, &mut l)
```

So for a tuple, an optional, a method of `Source`, and for one struct that holds both, `Both{ from: &l, to: &mut l }`, however it
is made: a literal, a function of the two, or a field assigned later.

**Why.** What the argument views, `l`, is not ended by a kill of `l@items`; only a plain reference was asked whether it reaches
what dies. The case of one struct could not be seen at all, as what a value views is a set and `l` was in it once. An origin now
says when two parts of one value refer to the same place (`twice`).

Holding both is no mistake by itself: a method that only writes a number, `self.to[0] += self.from[0]`, is accepted.

## Where the code is

| What | Where |
|---|---|
| The check | `over`, `doubled` in the loop over a call's kills, `crates/dz_flow/src/ties/body/calls.rs` |
| Two parts in one place | `mark_met`, `aggregate`, `crates/dz_flow/src/ties/body/views.rs`; the assignment in `body/stmts.rs` |
| The tests | `tests/errors/one_input_beside_another.dz`, `tests/run/references_beside_each_other` |

