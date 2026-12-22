---
id: D-0178
title: `(xs[0], xs[1])` keeps references to the elements
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-01](../audit-2026-12-22.md#lang-01).

```dz
fn main() {
    let mut xs = List<i32>()
    xs.push(1)
    xs.push(2)
    let t = (xs[0], xs[1])
    xs[0] = t.1
    xs[1] = t.0
    println!("{} {}", xs[0], xs[1])      // 2 2, not 2 1
}
```
`let x = xs[0]` copies a plain element (D-0140), and so do `if`, `switch` and block values. A tuple or array literal does not, there is no DZ0927 warning, and `let (a, b) = (xs[0], xs[1])` does the same. The usual way to write a swap silently gives the wrong answer. `[xs[0], 5]` is refused as "`&mut i32` and `i32`".

**The audit suggests: change it.** A part of a tuple or array literal should copy plain data, as a `let` does. An argument that alone decides a type parameter, `bigger(xs[0], 5)`, should too.
