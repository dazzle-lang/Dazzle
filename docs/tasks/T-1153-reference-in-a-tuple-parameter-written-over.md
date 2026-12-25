---
id: T-1153
title: Writing over what a reference in a tuple taken by value refers to is not refused
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

Safe code, accepted, that reads freed memory (T-1152 has it for a view struct):

```dz
fn f(w: (&mut List<Trail>, i32)) { w.0 = List<Trail>() }
```

with `let q = &ts[0]` in the caller, `f((&mut ts, 1))` and then `q`. A view struct taken by value is among the parameters whose kills are the
caller's, and no clause can say one, so it is `DZ0415`. A tuple is not.

## Where the code is

| What | Where |
|---|---|
| which parameters taken by value are | `taken`, `ends_viewed` in `crates/dz_flow/src/ties/body.rs` |
