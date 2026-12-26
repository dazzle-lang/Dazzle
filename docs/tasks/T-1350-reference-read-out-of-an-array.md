---
id: T-1350
title: A reference read out of an array by an index is not tied to what it refers to
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

**Critical.** RV-23 of the audit of references and views. Safe code, accepted, that reads freed memory:

```dz
let mut l = nums(5)
let a = [&l[0]]
let x = a[0]
l.reserve(1000)
println!("{}", x)
```

So for a slice of references, an array in a list, a tuple or a view struct, and however `x` was used: stored, given to a function
beside what kills `l`, given back by a block, returned `in` something else. And `let x = &a[0]`, `&t.0` and `&p.v`, where the part is
itself a reference. `a[0]` read after the kill was refused, and so was `x` of a `List<&i32>`.

`P{ v: a[0] }`, `(a[0], 1)`, `[a[0]]` and `let o: (&i32)? = a[0]` were refused whatever followed (`DZ0436`), and are accepted now.

## Built

- An element that is a reference is what the array keeps there, as a view struct's field that is one is: the views kept at the place, and none of the place.
- `&` of a place that holds a reference is that reference, since there is none to a reference (§5.2): what it refers to, and not where it is kept.

Only the walk that follows views does it. The one that chooses where memory goes asks what a value is in, and is as it was.

## Where the code is

| What | Where |
|---|---|
| an element, `a[i]` | `ExprKind::Index` in `crates/dz_flow/src/ties/body/exprs.rs`, `refers` |
| `&a[i]`, `&t.0`, `&p.v` | `ExprKind::Ref` there, `itself` |
| what is kept at a place | `load`, `kept_in` in `crates/dz_flow/src/ties/body/stored.rs` |
| the tests | `tests/errors/reference_kept_in_an_array_read_out.dz`, `tests/run/references_kept_in_an_array` |
