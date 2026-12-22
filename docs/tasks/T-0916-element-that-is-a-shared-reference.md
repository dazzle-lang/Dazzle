---
id: T-0916
title: assigning an element that is a `&T` writes through it, into a value that is not `mut`
milestone: M12
status: open
kind: bug
area: checker
---

Found on 2026-12-22, doing T-0911:

```dazzle
let a = 1
let b = 2
let mut h = [&a, &a]
h[0] = &b
println!("{} {} {}", a, h[0], h[1])      // 2 2 2
```

It wrote 2 into `a`, which is not `mut`, through a shared reference. `r = &b` for a local `let mut r: &i32` is refused (`DZ0507`). The same on a `List<&i32>`, `v[0] = &b`, is C that does not compile, with [T-0912](T-0912-field-of-a-reference-in-a-mutable-list.md).

**For the user to say** what `h[0] = &b` should mean: point the element at `b`, as it does for a `&str`, or be refused as the local is. It must not write into `a`.
