---
id: T-1404
title: A trait's default that returns a `Self` got from a local one is not asked what its `drop` gives back
milestone: M22
status: open
kind: bug
area: ties
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker, which is being written, which refuses it; today's accepts it. `once` ends as `twice` returns, and where `Self` is a view struct with a `drop`, that runs first: "drop 1" is printed before the result is read. Written out over `W`, in no trait, it is `DZ0413`. A
`drop` that frees what the result views would leave it dangling.

```dz
trait Grown {
    fn grow(&self, by: i32) -> Self
    fn twice(&self) -> Self {
        let once = self.grow(1)
        return once.grow(2)
    }
}
view struct W {
    pub s: &i32
    pub mine: i32
    tie @s = s
}
impl Drop for W {
    fn drop(&mut self) {
        println!("drop {}", mine)
    }
}
impl Grown for W {
    fn grow(&self, by: i32) -> W in self {
        return W{ s: s, mine: by }
    }
}
fn main() {
    let mut k = 3
    let a = W{ s: &mut k, mine: 4 }
    let b = a.twice()
    println!("{}", b.s)
}
```
