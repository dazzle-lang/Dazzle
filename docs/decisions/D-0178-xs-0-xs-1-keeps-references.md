---
id: D-0178
title: `(xs[0], xs[1])` keeps references to the elements
status: decided
---

**Decided by the user, 2026-12-23: change it** (spec §11.2, r354, T-0931). Raised by the audit of 2026-12-22, [LANG-01](../audit-2026-12-22.md#lang-01).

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

**Decided.** A part of a tuple or array literal that nothing gives a type is the element's value, by
D-0140's rule: plain data is copied, and an element that is not is `DZ0402`, whose fix writes `&`.
An argument that decides a type parameter takes a plain element's value too; one that is not plain
data stays the error it was, `DZ0517`.
