---
id: T-1659
title: an iterator that owns its elements, given by value, gives an item that outlives it
milestone: none
status: done
kind: bug
area: flow
filed: 2027-01-02
---

Safe code read freed memory, in 0.6.0 and every version since. Found while looking for T-1656's neighbours.

```dz
fn first<view I: Iterate>(it: I) -> I::Item in it {
    let mut walk = it
    return walk.get()
}

let a = first(Wave{ scores: List<i32>([1, 2]), at: 0 })     // a struct whose `get` gives a `&i32` in its own list
println!("{}", a)                                          // printed -308211104
```

A body that has a `T` and knows nothing of it hands on one it was given, so a `T` that comes back from a call is not in the value. An `I::Item` was taken for the same. It is not: a method of the value's made it, and a struct that owns what it lends has gone
with the call. Now that is `DZ0413` at the use, also for a list of the items, and for a view struct given by value that holds the iterator. An iterator that views what it walks, as `xs.iter()`, is as before.

It makes valid code an error only where an iterator both owns its elements and lends them, which nothing in `std` does.

| What | Where |
|---|---|
| what is given by value and goes with the call | `views_of`, `may_be_its_own`, `crates/dz_flow/src/steps/ties/clauses.rs` |
| the test | `tests/errors/iterator_lends_its_own.dz` |
