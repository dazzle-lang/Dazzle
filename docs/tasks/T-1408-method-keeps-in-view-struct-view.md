---
id: T-1408
title: A method keeps in a view struct a view of the struct's own list, and nothing says so
milestone: M22
status: open
kind: bug
area: ties
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker (T-1394), which refuses it; today's accepts it. `f` keeps in `v` a view of the struct's own `list`. A view struct's field is taken to view what is outside it, so what `s.v` gives is not ended as `s.list` grows, in safe code: AddressSanitizer
says use after free. It goes with T-1403: the new checker asks for a `sends`.

```dz
view struct S {
    pub list: List<i32>
    pub v: &[]i32
    pub fn f(&mut self) {
        v = list[..]
    }
}
fn main() {
    let other = [1, 2]
    let mut l = List<i32>()
    l.push(5)
    let mut s = S{ list: l, v: other[..] }
    s.f()
    let w = s.v
    s.list.reserve(1000)
    println!("{}", w[0])
}
```
