---
id: T-0916
title: assigning an element that is a `&T` writes through it, into a value that is not `mut`
milestone: M12
status: done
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

**Done** (2026-12-22, r335): the user's answer (2026-12-22): it points the element at `b`. So does a tuple's part, `t.0 = &b`, which was refused, and an element of a `List<&T>`, which was C that did not compile. The ties check follows the new reference as it follows a `&str` stored there; without that, `h[0] = &c` with `c` in an inner block was read after `c` died. One other way to write what is only lent is closed: `let p: &mut i32 = &mut h[0]` compiled for an array of `&i32` and wrote into a value that is not `mut`, though §5.2 already said it is refused. And making `v[0].text` compile (T-0912) would have let `v[0].x = 5` write through a `List<&P>`, so what is written needs every reference on the way to be a `&mut` (`writes_through`, `crates/dz_check/src/check/places.rs`). `tests/run/reference_elements`, `tests/errors/reference_element_dangles.dz`, `written_through_shared_element.dz`.
