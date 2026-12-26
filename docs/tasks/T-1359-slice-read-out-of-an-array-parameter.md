---
id: T-1359
title: A slice read out of an array parameter is a view of nothing
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

**Critical.** Found by `tools/fuzz_views.py` (`arrs_sto`, `arrs_stor`, `arrs_retz`), and what is left of RV-23's family. Safe code, accepted, that reads freed memory:

```dz
fn go(h: [2]&[]i32, o: &mut List<&i32>) kills o { o.push(&h[1][0]) }
```

It needs `sends h to o`, as an array of `&i32` or a plain slice does. So with `h: &[2]&[]i32`, with `let x = h[1]` first, and with `&h[1][0]` returned under another parameter's tie.

## Built

What a slice or a text read out of a parameter views is the caller's, and is named by the parameter's place, as what a reference there refers to is. It was named only where the
body had stored something in the parameter too.

## Where the code is

| What | Where |
|---|---|
| an element of an array | `ExprKind::Index` in `crates/dz_flow/src/ties/body/exprs.rs` |
| the test | `tests/errors/slice_read_out_of_an_array_parameter.dz`, the valid neighbours among them |
