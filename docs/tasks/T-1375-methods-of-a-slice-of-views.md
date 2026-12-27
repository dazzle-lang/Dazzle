---
id: T-1375
title: `len()`, `get` and `slice` on a slice of views are not found
milestone: M22
status: done
kind: bug
area: std
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. `rows.len()`, of `rows: &[]&str`, was "`usize` is not callable": `Elements` and `ElementsMut` were for a slice whose elements are no views, so the call fell to the
`len` field. `is_empty`, `get`, `slice`, `get_mut` and `slice_mut` were missing the same way, where a `List<&str>` has them all.

**Built**: both are for a slice of anything, `impl<view T>`, and their `Item` is a `view type`. What they hand back is tied as before.

## Where the code is

| What | Where |
|---|---|
| the traits | `crates/dz_project/src/std/core/elements.dz` |
| the tests | `tests/run/slices_of_views`, `tests/errors/element_of_a_slice_of_views_kept.dz` |
