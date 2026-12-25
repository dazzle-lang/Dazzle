---
id: T-1139
title: A reference to a view in a field read through self is C that does not compile
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

Found while fixing T-1136. A `&mut &[]T` field of a view struct, read through `&self`, was C that no compiler takes:

```dz
view struct H {
    pub r: &mut &[]i32
    pub fn first(&self) -> i32 { return r[0] }
}
```

`(*self).r.ptr`, where `r` is a pointer to the slice. Through `&self` a field is read as if it were a `&`, and a `&` of a view is the view itself in C (`lends_view`), so the emitter took the field's place for the slice. Through `&mut self`, or by a local, it was right.

## Built

A field whose declared type keeps a pointer to a view is loaded as one however the struct is reached. `tests/run/reference_to_a_view_in_a_field` reads, slices, loops over, prints and hands on such fields of a slice, text and a mutable slice, through `&self`, `&mut self`, a `&` parameter and a view struct inside another.

## Where the code is

| What | Where |
|---|---|
| a field read | `ExprKind::Field` in `crates/dz_c/src/lower/exprs.rs` |
| what is a pointer to a view in C | `keeps_pointer` in `crates/dz_c/src/lower/places.rs` |
