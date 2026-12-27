---
id: T-1392
title: A plain field of a view struct made where it is used is read after its block
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

**Critical.** Found 2026-12-27 while building T-1140; accepted by every version tried. Safe code that reads a dead local.

```dz
view struct Peek {
    pub at: usize
    pub text: &[]i32
    pub fn num(&self) -> &usize in self.at { return &at }
}
let mut ns = List<&usize>()
{
    ns.push(Peek{ at: 7, text: a[..] }.num())
}
println!("{}", ns[0])
```

T-1140 gave such a struct a place of its own where the method gives back a reference to a view. One that gives back a reference to a plain field needs it too (`views_lent` in `ties/held.rs`).

Done 2026-12-27: the second reference checker refuses it, and decides in `dz check` beside the first (T-1434). Test: `tests/errors/views_that_leave_with_no_name.dz`.
