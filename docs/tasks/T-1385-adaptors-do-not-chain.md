---
id: T-1385
title: `xs.filter(…).map(…)`: what `map`, `filter` and `indexed` give has none of them
milestone: M22
status: done
kind: feature
area: std
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. T-0432 gave them to containers; an iterator is mapped by `Map(it, f)`. So a chain is written inside out, and `DZ0520` on `Filter` says only "unknown method", with a second error for the closure's
parameter.

```dz
fn main() {
    let mut xs = List<i32>()
    xs.push(4)
    for x in xs.filter(fn(x) { return x > 1 }).map(fn(x) { return x + 1 }) {
        println!("{}", x)
    }
}
```

`Iterate` could have the three as `Iterable` does, taking the iterator (`self` by value is not a receiver, §7.3), or `Map`, `Filter` and `Indexed` could be `Iterable`. Until then the message
should say `Map(xs.filter(…), f)`.

## Built (2027-01-01)

`Filter`, `Map`, `Indexed` and the six iterators of `std` that can be copied are `Iterable`, whose `iter()` is a clone of themselves, so they inherit the three methods a container has. Three things
stood in the way:

- **A type around itself without end.** `Iterable::filter` gives a `Filter<Iter>`. Inherited by a `Filter`, and made with each instance of it, it
  asked for a `Filter<Filter<…>>`, and that for the next: `DZ0536`, or a compiler that did not end, each deeper type being twice the
  work. A method that a generic implementation inherits and whose result is a type around `Self`, or around what the implementation chose for the
  trait, is now made for each call of it, as one with type parameters is (`TypeTable::inherited_per_call`).
- **A later loop refused.** After a chain of three, the next loop over the same list was `DZ0413`. The reference check took the function in the
  result of `xs.map(f)`, which is `in (self@*, f)`, to be perhaps a new closure that captured something in `xs`, and kept that place for the next call. No
  closure that captured anything can be returned, so it now takes only those that are there to be seen (`Walk::shows_its_closures`).
- **Time that doubled with each step.** The same: `filter`, `map` three times over did not end in 8 s, and takes 0.3 s (a debug build of `dz`).

A method of one's own struct that gives its own type around itself, `fn up(&self) -> W<W<T>>`, is `DZ0536` as before.

| What | Where |
|---|---|
| Which inherited methods are made per call | `crates/dz_check/src/impls.rs`, `inherited_per_call`; used by `dz_mono` (`want_impl_method`, `impl_defaults`) and `dz_c` (`impl_fn_name`) |
| Which closures a result may be | `crates/dz_flow/src/steps/ties/clauses.rs`, `views_from`, `shows_its_closures` |
| The implementations | `crates/dz_project/src/std/collections/`, at the end of each iterator's file |

Tests: `tests/run/chained_adaptors`, `tests/errors/chain_kept_past_what_it_reads.dz` (ten chains and closures that must be refused).

**Left.** `map` cannot give a reference, `units.map(fn(u) { return &u.name })`: its `U` is not a `view` parameter (`DZ0517`).
