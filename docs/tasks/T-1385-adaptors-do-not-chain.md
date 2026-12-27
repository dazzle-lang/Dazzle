---
id: T-1385
title: `xs.filter(…).map(…)`: what `map`, `filter` and `indexed` give has none of them
milestone: M22
status: open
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
