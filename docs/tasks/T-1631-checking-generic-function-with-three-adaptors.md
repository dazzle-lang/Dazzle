---
id: T-1631
title: Checking a generic function with three adaptors in a row takes minutes
milestone: none
status: open
kind: bug
area: flow
filed: 2027-01-01
---

Found with T-1630, and older than it. `dz check` of this does not end within a minute with a debug build of `dz`:

```dz
fn g<view I: Iterate + Clone>(it: I, keep: view fn(I::Item) -> bool) -> i32 {
    let mut n = 0
    for _ in Filter<I>(it, keep).map(fn(x) { return 1 }).filter(fn(x) { return x > 0 }) {
        n += 1
    }
    return n
}
```

With two adaptors it takes a second, and so does a chain of any length over a container whose type is known.

T-1630 took out the work that was done twice. What is left is work on places that differ: one call of `walked_down` visits 67,000 places (18 s), for 118 slots that end
up with about 470 views each, and the body is gone over about ten times. Nearly all those views are of places whose root is `Caller(slot)`
(`Walk::caller`), what the caller may have put in a slot that nothing else says anything of: each level of the chain makes such places under the last one's, for
each type a view there may have, and the number of slots with something in them goes 56, 147, 419, 819.

To fix it, fewer places have to stand for the same. That changes what the checker can tell apart, so it is held against `docs/soundness-ties.md`, and not a
matter of speed alone.

| What | Where |
|---|---|
| what a callee may leave where | `walked_down`, `crates/dz_flow/src/steps/ties/calls.rs` |
| a place the caller filled | `caller`, `written_through`, `crates/dz_flow/src/steps/ties/clauses.rs` |
