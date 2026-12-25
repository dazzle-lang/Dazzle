---
id: T-1300
title: An index may free the memory of what it indexes
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

Found by hand at the start of the audit of references and views (RV-04), critical. Safe code, accepted, that reads
or writes freed memory:

```dz
let v = l[..]
println!("{}", v[more(&mut l)])
```

`more` pushes to `l`. So for a write, `+=`, a cut `v[more(&mut l)..]`, a slice a call gives, and the fixed array in a
list's element, `b.rows[0][add_row(&mut b)]`. `v.get(more(&mut l))` was refused, and so was every operator, assignment,
literal and call tried.

## Built

What is indexed or cut is held while the index and the bounds run, as a receiver is while its arguments do, and is read
after them. The place itself stays where it is: `a[bump(&mut a)]`, `a` an array, is right as it was.

## Where the code is

| What | Where |
|---|---|
| Holding the base | `held_while`, `crates/dz_flow/src/ties/body/places.rs` |
| Its two uses | `Index` and `SliceRange`, `crates/dz_flow/src/ties/body/exprs.rs` |
| The tests | `tests/errors/index_frees_what_it_indexes.dz` |
