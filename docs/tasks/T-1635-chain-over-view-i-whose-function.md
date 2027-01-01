---
id: T-1635
title: A chain over a `view I` whose function captured a slice is refused: the slice is taken for put in the iterator
milestone: none
status: open
kind: bug
area: flow
filed: 2027-01-01
---

Found with T-1631, and older than it: `master` refuses it since chains exist (T-1385, r552), which is after 0.6. This is right, and refused:

```dz
fn three() -> List<i32> { return List<i32>([3, 3, 3]) }

fn plain<view I: Iterate + Clone>(it: I, keep: view fn(I::Item) -> bool) -> i32 {
    let own_ = three()
    let s = own_[..]
    let mut n = 0
    for _e in Filter<I>(it.clone(), keep).map(fn(_x) { return s[0] + 0 }) {
        n += 1
    }
    return n
}

on start() {
    let xs = three()
    println!("{}", plain(xs.iter(), fn(x) { return x > 0 }))
}
```

```
error[DZ0413]: `it` is left pointing into `own_@items`, which has ended
   |
10 |     return n
   |     ^^^^^^^^ the caller gets `it` back here
```

and seven more of the same place, for `keep.0`, `it.1` and so on, which is a second fault: one mistake is one error. With `own_[0]` in the closure in place of `s[0]` it is accepted, and so it is over a container whose type is known.

**Why is not known.** The closure captured a slice by value and not a name, so it is a view that the caller could be given, and something in the loop is taken to put it in what `it` views. `it` is only cloned here.
`fuzz_closures --only chain_unsaid_other` has such chains.

| What | Where |
|---|---|
| what a callee may leave where | `walked_down`, `crates/dz_flow/src/steps/ties/calls.rs` |
| the programs | `chain_cases` in `tools/fuzz_closures.py`, `unsaid_other` |
