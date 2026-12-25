---
id: T-1152
title: Writing over what a reference field refers to is not held to the kills clause
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

Safe code, accepted, that reads freed memory:

```dz
view struct Write { pub items: &mut List<Trail> }

fn f(w: &mut Write) { w.items = List<Trail>() }
```

with `let q = &ts[0]` in the caller, `f(&mut w)` and then `q`. So through `&mut self` and a `Write` taken by value.

## Built

An assignment through a `&mut` in a field is compared with the clause by what the value it refers to owns, `w.items@items` and the rest, and a clause
that ends at such a field names the same.

## Where the code is

| What | Where |
|---|---|
| the comparison | `referred_to`, `written_over` in `crates/dz_flow/src/ties/body.rs` |
| the tests | `tests/flow/reference_field_written_over.dz`, `tests/run/reference_field_written_over` |
