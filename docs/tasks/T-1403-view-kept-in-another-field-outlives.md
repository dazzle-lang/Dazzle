---
id: T-1403
title: A view of a list, kept by a method in another field of its view struct, outlives the list's storage
milestone: M22
status: done
kind: bug
area: ties
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker, which is being written, which refuses it; today's accepts it. `a` keeps a view of `list` in `cur`, `grow` moves the list's storage, and `w.cur[0]` reads what was freed, in safe code. The body of `a`
says nothing to its caller, where a function that keeps in one parameter a view of another says `sends`. It goes with T-1391 to T-1393: the new checker closes it.

```dz
view struct W {
    pub list: &mut List<i32>
    pub cur:  &[]i32

    pub fn a(&mut self) {
        cur = list[..]
    }
    pub fn grow(&mut self) kills self.list@items {
        list.reserve(1000)
    }
}
fn main() {
    let mut xs = List<i32>()
    xs.push(1)
    let ys = [5, 6]
    let mut w = W{ list: &mut xs, cur: ys[..] }
    w.a()
    w.grow()
    println!("{}", w.cur[0])
}
```

Written with `sends self.list to self.cur` the method is accepted by both checkers, and the caller is told as `grow` ends it (`tests/steps/view_of_another_field_sent.dz`).

Done 2026-12-27: the second reference checker refuses it, and decides in `dz check` beside the first (T-1434). Test: `tests/errors/view_kept_in_another_field.dz`.
