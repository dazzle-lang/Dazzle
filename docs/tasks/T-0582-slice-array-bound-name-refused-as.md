---
id: T-0582
title: A slice of an array bound to a name is refused as a temporary array
milestone: none
status: done
kind: bug
area: checker
---

`let b: &[]u8 = &a`, where `a` is an array bound by `let`, is refused with `DZ0507`,
"temporary array". Spec §5.3 refuses only a literal. `= a` and `= a[..]` are accepted.

## What was done (2026-12-12)

`reject_temporary_slice` asked whether the value stored was a place, and `&a` is a borrow of
one, not a place itself. It asks of what `&` or `&mut` borrows now, so `let b: &[]u8 = &a`
and `let c: &mut []i32 = &mut m` are the array as a slice, as `a[..]` is, and `&[1u8, 2]`
stays refused. `dz_flow` follows the slice as it does `a[..]`'s.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs` | `reject_temporary_slice` |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
