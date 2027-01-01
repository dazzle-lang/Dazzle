---
id: T-1634
title: A chain over a `view I` kept in a local first is refused: each step is taken for a guard of the one before
milestone: none
status: open
kind: bug
area: flow
filed: 2027-01-01
---

Found with T-1631, and older than it: `master` refuses it since chains exist (T-1385, r552), which is after 0.6. This is right, and refused:

```dz
fn three() -> List<i32> { return List<i32>([3, 3, 3]) }

fn kept<view I: Iterate + Clone>(it: I, keep: view fn(I::Item) -> bool) -> i32 {
    let low = three()
    let step = Filter<I>(it.clone(), keep).map(fn(_x) { return low[0] + 0 })
    let mut n = 0
    for e in step {
        n += e
    }
    return n
}

on start() {
    let xs = three()
    println!("{}", kept(xs.iter(), fn(x) { return x > 0 }))
}
```

```
error[DZ0413]: used after the memory it points into was killed: `Filter<I>(it.clone(), keep)`
  |
5 |     let step = Filter<I>(it.clone(), keep).map(fn(_x) { return low[0] + 0 })
  |     ------------------------------------------------------------------------ this drop kills `Filter<I>(it.clone(), keep)`
7 |     for e in step {
  |              ^^^^ points into `Filter<I>(it.clone(), keep)`
```

The same over a container whose type is known, `xs.filter(f).map(g)` kept in a local, is accepted, and so is the chain written in the `for`. So is this one with each step in a local of its own, which is what to write until then.
`fuzz_closures --only chain_unsaid_kept` has 11 such chains.

**Why, as far as it was looked at.** `map` is `in (self@*, f)`, "anywhere under what it is called on, what that owns included". For a `SliceIter` nothing is owned, so all that is left is what it views. An `I` may own memory, so the result may point
into it, and the `Filter` is a temporary that ends with the statement. But a step makes a copy, `iter()`'s `self.clone()`, and a copy of an `I` points into what the first viewed and never into the first. Whether the signature should say that, or the check find
it, is to be settled: the first is a change to what a library writes, `in` has no word for it today.

| What | Where |
|---|---|
| `map`, `filter` and `indexed`, and their `in` | `crates/dz_project/src/std/core/iterate.dz` |
| what a clause stands for | `crates/dz_flow/src/steps/ties/clauses.rs` |
| the programs | `chain_cases` in `tools/fuzz_closures.py`, `good_kept` and `unsaid_kept` |
