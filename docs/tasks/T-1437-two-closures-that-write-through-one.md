---
id: T-1437
title: Two closures that write through one captured mut run at the same time
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker (T-1436); accepted by `dz check` until then. A closure captures `n`, a `&mut`, by a `&` to it, and the first check takes what is captured so to be only read. Each function should leave 200000:
four runs printed 192978, 117379, 200000 and 200000 for the first, and 114319, 189224, 200000 and 200000 for the second.

```dz
fn many(x: &mut i32) {
    for _ in 0..100000 {
        x += 1
    }
}
fn both(n: &mut i32) {
    let again = fn() { many(&mut n) }
    parallel {
        again()
        again()
    }
}
fn two(n: &mut i32) {
    let a = fn() { many(&mut n) }
    let b = fn() { many(&mut n) }
    parallel {
        a()
        b()
    }
}
fn main() {
    let mut n = 0
    both(&mut n)
    println!("{}", n)
    let mut m = 0
    two(&mut m)
    println!("{}", m)
}
```

Fixed by T-1436, whose check asks the closure's body what it writes: `DZ0424` for both, and `DZ0425` until they say `lends n` (§22.7, §22.12). `tests/errors/closures_together_write_one_thing.dz`, and beside it what is
right: `tests/flow/closures_together_write_things_apart.dz`.
