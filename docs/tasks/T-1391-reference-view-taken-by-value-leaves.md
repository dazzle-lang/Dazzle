---
id: T-1391
title: A reference to a view taken by value leaves the function in a struct, a tuple or a list
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

**Critical.** Found 2026-12-27 while building T-1140; accepted by every version tried. Safe code that returns the address of its own parameter.

```dz
view struct W { pub r: &&[]i32 }
fn kept(a: &[]i32) -> W in a { return W{ r: &a } }
fn paired(a: &[]i32) -> (&&[]i32, i32) in a { return (&a, 1) }
view struct Peek { pub at: usize, pub text: &[]i32 }
fn number(p: Peek) -> &usize in p.at { return &p.at }
```

`-> &&[]i32 in a` with `return &a` is refused (`DZ0414`); inside anything else it is not. With `--release`, GCC says that the address of a local is returned.

What it must do: `in a` says that the result is in what `a` views. A part of the result that refers to `a` itself, which dies with the call, is `DZ0414` wherever it is in the result's type.

Done 2026-12-27: the second reference checker refuses it, and decides in `dz check` beside the first (T-1434). Test: `tests/errors/views_that_leave_with_no_name.dz`.
