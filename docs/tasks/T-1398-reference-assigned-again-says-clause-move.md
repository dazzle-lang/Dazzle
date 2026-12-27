---
id: T-1398
title: `at = &mut b.left`, of a `let mut at = &mut …`, does not say that a reference stays where it is
milestone: M22
status: open
kind: bug
area: checker
filed: 2026-12-27
---

Found by a critical review of the compiler, and still so at r503. A reference cannot be made to refer to something else (§5.2, `DZ0507`), so `at = &mut b.left` writes over what `at` refers to. With a `Box<Node>` that gives `DZ0415`, that the function kills `b.left`, and `DZ0402`,
that a `Box<Node>` cannot be moved out of a reference, whose help is `.clone()`. Neither says what is wrong. With a plain struct it is `DZ0507`, which does, and it should be here too, alone.

```dz
struct Node {
    pub id: i32
    pub left: Box<Node>
}

fn last(b: &mut Node) {
    let mut at = &mut b.left
    at = &mut b.left
    let _ = at
}

fn main() { }
```
