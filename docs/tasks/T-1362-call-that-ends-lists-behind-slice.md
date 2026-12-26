---
id: T-1362
title: A call that ends lists behind a slice in a view struct or a list ends the slice's own memory too
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Valid, and refused. Found by `tools/fuzz_nest.py --valid` (T-1361); it was so before.

```dz
fn g(x: &mut List<&mut []List<i32>>) kills x[*][*]@items { x[0][0].reserve(1000) }

let v2 = v1[..]            // `v1` a `List<List<i32>>`
v3.push(v2)
g(&mut v3)
println!("{}", v3[0][0][0])    // DZ0413: killed `v1@items`
```

`g` grows a list in `v1` and moves none of `v1`'s own items, so the slice `v2` is still good. The caller ends what `v3` views,
`v1@items`, whole. `ended_through` finds the right place, `v1[*]@items`; the older rule in `ended_in_elements`, for a local that
is a container of views, adds the views themselves whatever the clause goes on to name.

It was not only an odd nesting. A view struct over the rows of a grid, with `pub fn add(&mut self, i: usize, n: i32) kills
self.rows[*]@items`, could be called once: the second call was refused, since the first was taken to end `l@items`.

## What was done

- `ended_in_elements` stops at what `ended_through` found, where the clause goes on into the elements and the types say how. A list that
  a reference led to, and that no field names, is ended whole, `x[*]@items`: a list of `&mut List`s has one name for its memory and its elements'.
- `viewed_through`, for a slice in a view struct's field, follows the clause into what the slice is of, `l[*]@items`, instead of ending all of
  `l`. Only where the elements there are of the slice's own type; otherwise all of it still ends.

Checked: 0 of 2750 programs four deep accepted, the audits' 916 and 1966, 60 random ones, and 26 written against this change (part of a list, an index that is
a variable, two slices in one struct, an array's rows, a slice of slices).

## Where the code is

| What | Where |
|---|---|
| the older rule | the `is_view_holder` branch of `ended_in_elements` in `crates/dz_flow/src/ties/body/views.rs` |
| a slice in a field | `in_what_a_slice_is_of` and `viewed_through`, the same file |
| the walk that takes its place | `ended_through` in `ties/body/behind.rs` |
| the tests | `tests/run/lists_behind_slices`, `tests/errors/slice_in_a_view_structs_field.dz` |
