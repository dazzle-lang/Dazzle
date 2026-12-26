---
id: T-1362
title: A call that ends lists behind a slice in a view struct or a list ends the slice's own memory too
milestone: M22
status: open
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

## Where the code is

| What | Where |
|---|---|
| the older rule | the `is_view_holder` branch of `ended_in_elements` in `crates/dz_flow/src/ties/body/views.rs` |
| the walk that may take its place | `ended_through` in `ties/body/behind.rs` |
