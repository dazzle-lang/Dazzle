---
id: T-1143
title: A view stored through the name a for over an iterator gives is forgotten
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-25
---

Found in the review of T-1136. Safe code, accepted, that reads freed memory:

```dz
let mut m = HashMap<i32, &[]i32>()
m.insert(1, a[..])
{
    let b = nums(9)
    for &mut x in m.values_mut() { x = b[..] }
}
if let &y = m.get(&1) { println!("{}", y[0]) }     // heap-use-after-free
```

So did `let q = &mut x` and `q = b[..]`, a view struct's field, `x.v = b[..]`, a tuple's part, `x.push(b[..])` on a list of
views, and a program's own iterator whose `Item` is a `&mut T`. Refused already: a loop written by hand, `for _, &mut x in
m`, `get_mut`, a `List`, a `SlotMap`'s `values_mut`, which is a slice.

## Built

- A `for` over a view struct is followed to what the struct views. Where a name of the loop refers to something that keeps a
  view, what the struct points into is among the answers too, so what is stored through the name is kept in the map.
- A map with nothing in it, or a slice of empty slices, is no longer taken for static text there.

`parallel for` takes a `List`, a slice or a range, not a program's own iterator (`DZ0432`), so its form is a list's, which is
held in the test as well.

`for &mut l in m.values_mut() { l.push(v) }` with a `v` that lives is refused now, "the loop goes on over memory its body
killed". It is valid, and was accepted only because the store was not seen; the same loop over lists of numbers was refused
before. T-1148 is for both.

`tests/flow/view_stored_through_a_loop_s_name.dz` holds 24 ways, 13 of which the compiler of before accepted in whole or part;
`tests/run/view_stored_through_a_loop_s_name` what stays valid.

## Where the code is

| What | Where |
|---|---|
| what a `for` over an iterator walks | `iterated_view` in `crates/dz_flow/src/ties/body/elements.rs` |
| whether a name of the loop refers to a view | `refers`, `StmtKind::For` in `ties/body/stmts.rs` |
| the argument | `docs/soundness-ties.md`, section 7 |
