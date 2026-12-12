---
id: T-0572
title: `or` on a `(&str)?` or `(&[]T)?` held in a local or a parameter needs `unsafe`
milestone: none
status: done
kind: bug
area: ownership
---

Spec §5.3 and §5.6 say `or` gives back the view an optional holds, in safe code. For a
`(&str)?` or a `(&[]T)?` held in a local or a parameter, `s or return` is refused with
`DZ0418`, "this pointer has no tie". A `(&i32)?` parameter works, and so does the result of a
tied call used directly (`str::from_utf8(a[..]) or return`).

## What was done (2026-12-12)

It was not the binding: a local made from a tied call kept its tie, and a parameter has none.
`or_pointer`, which says whose `or` and `if let` turn a pointer into a reference, still listed
`(&str)?` and `(&[]T)?` as pointers. They were `^str` and `^[]T` before D-0138 (r179), which
made them a reference or nothing, as `(&T)?` is; T-0323 took `(&T)?` out of that function and
left these two. They are out now: only safe code makes one, so `or` and `if let` on one need
no `unsafe`, from a parameter as from a local. `^T`, `own ^T` and C's text are still
pointers there (`tests/flow/untied_pointer.dz`).

`typed` takes each as a parameter with `or return` and `if let`.

| Where | |
|---|---|
| `crates/dz_flow/src/ties.rs` | `or_pointer`: which types `or` treats as a pointer |
| `crates/dz_flow/src/ties/body.rs` | `ExprKind::Or` and `if let`, where an untied one is DZ0418 |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
