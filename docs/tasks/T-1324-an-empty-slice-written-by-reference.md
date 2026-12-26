---
id: T-1324
title: An empty slice written by reference is refused where one may be kept
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-26
---

Valid code, refused, found while doing T-1321:

```dz
view struct H { pub s: &[]i32 }
fn clear(h: &mut H) { h.s = &[] }      // DZ0413: `h` is handed a view of `[]`, which dies as the function returns
```

**Cause.** T-1122 (D-0228) gave `[]` the slice's own type where a slice is wanted, and left `&[]` a reference to an array of none: a
temporary, whose end ended the view. So it was refused behind any `&mut`, returned, given to a `(&[]T)?` and in a list, and
`const &[]T` did not take it at all.

**Done.** `&[]` where a slice is wanted, or an optional of one, is the literal `[]` is there. `&[]` for a `&mut []T` is still
`DZ0501`: that is `&mut []`. Where no slice is wanted it is a reference to an array of none, as before. §5.3 said the last of it
in every place, which D-0228's own text did not ask for, so the sentence is changed.

**A part of a caller's tuple.** `t.0 = &[]` for `t: &mut (&[]i32, i32)` was `DZ0436` whatever was put there, since naming the part
was taken as reading it. Only written, it is not read; what is put there needs the `sends` a field does, and a caller follows it. A `&mut` in
the part, written through, is still read and still refused.

**Accepted before this already:** `look.text = "c"` over a dead view, and an optional `= none`:
`replaced_whole` does it. They are in the test now.

**Left.** A struct with **two** fields that hold views, one of them dead: writing over the dead one is still refused, as the check keeps
one set for the struct and cannot tell whose view died. Writing the whole struct is the way.

## Where the code is

| What | Where |
|---|---|
| `&[]` as the slice `[]` is | `ExprKind::Ref` in `crates/dz_check/src/check/exprs.rs`; `wants_slice`, `array_literal`, `slice_wanted` in `aggregates.rs` |
| A part only written | `tuple_part`, `crates/dz_flow/src/ties/body/places.rs` |
| Which views a write to a part replaces | `replaced_whole`, `crates/dz_flow/src/ties/body/stored.rs` |
| Tests | `tests/run/empty_slice_by_reference`, `tests/errors/empty_slice_by_reference.dz`, `tests/errors/empty_slice.dz` |
