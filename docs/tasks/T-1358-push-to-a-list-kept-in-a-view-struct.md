---
id: T-1358
title: A push to a list that a view struct keeps is taken to end what its views are of
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found while testing T-1353. Valid code, refused (`DZ0413`, "this call kills `a`"), and older than the audit's fixes:

```dz
view struct Slices { pub xs: List<&[]i32> }
let mut s = Slices{ xs: List<&[]i32>() }
s.xs.push(a[..])
println!("{}", s.xs[0][0])
```

So for a map, `m.m.insert(1, &a[1])` twice, and a list in a view struct in another. The list alone, in a local, was accepted.

## Built

A clause that names something through a view struct's field ends what the field views: `kills w.items`, with `items` a `&mut List<T>`, ends that list. A container kept in the field by value was taken for such a
view, so ending its own `@items` ended whatever its elements are of. What it owns is its own memory now. Where the views in it are `&mut`, a kill of all of it still ends what may be
freed through them; where they are not, nothing can be. A view struct kept in another is followed to its own field.

## Where the code is

| What | Where |
|---|---|
| what a kill through a field ends | `viewed_through` in `crates/dz_flow/src/ties/body/views.rs` |
| a container's own memory | `is_own_memory`, `lends_mutably` there |
| the tests | `tests/errors/list_kept_in_a_view_struct_changed.dz`, `tests/run/list_kept_in_a_view_struct` |
