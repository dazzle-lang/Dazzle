---
id: T-1351
title: A reference to an element of a slice, kept in a view struct and read back, ends with nothing
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

**Critical.** RV-24 of the audit of references and views. Safe code, accepted, that reads freed memory:

```dz
let mut l = nums(3)
let v = l[..]
let o = P{ v: &v[0] }
let z = o.v
l.reserve(1000)
println!("{}", z)
```

So with `l = nums(900)`, with a tuple, and with `o.v` given to a function beside `&mut l`. `P{ v: &l[0] }`, and `o.v` read after the kill, were refused.

## Built

An element of a slice of a list has the list's storage as its tie, `l@items`, as one got through the list's own `[]` has. It had `l@items[*]`, which
is spelt `l[*]` as every element of a list is, and that says nothing of the storage.

A mistake that was told twice, once for the storage and once for the element, is told once: the four flow tests that pinned both lost the second,
each a line below the first, in the same function.

## Where the code is

| What | Where |
|---|---|
| an element of a slice | `index_origins_at` in `crates/dz_flow/src/ties/body/elements.rs` |
| how a tie is respelt | `canonical` there, called by `field` in `crates/dz_flow/src/ties/body/places.rs` |
| the test | `tests/errors/element_of_a_slice_kept_in_a_view_struct.dz` |
