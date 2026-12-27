---
id: T-1393
title: A generic body does not know that its result may refer into its own parameter
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

**Critical.** Found 2026-12-27 while building T-1140; accepted by every version tried, and T-1140 adds one more function to give as `f`. Safe code that returns the address of its own parameter.

```dz
fn apply<view T, view U>(mut x: T, f: fn(p: &mut T) -> U in p) -> U in x@* {
    return f(&mut x)
}
```

`f` gives a `U` that is in `p`, the reference to `x`, so a `U` may be a reference to `x` itself, which dies with the call. The body takes it for one of what `x` views. The same goes for `-> T::Item`
of an iterator taken by value whose `Item` is a reference to a view that it holds.

What it must do: a `U` that comes from a `&mut x` may refer to `x`, so the return is `DZ0414`; a caller that means what `x` views takes `x` as a reference.

Done 2026-12-27: the second reference checker refuses it, and decides in `dz check` beside the first (T-1434). Test: `tests/errors/views_that_leave_with_no_name.dz`.
