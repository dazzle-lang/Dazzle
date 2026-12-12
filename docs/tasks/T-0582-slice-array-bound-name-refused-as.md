---
id: T-0582
title: A slice of an array bound to a name is refused as a temporary array
milestone: none
status: open
kind: bug
area: checker
---

`let b: &[]u8 = &a`, where `a` is an array bound by `let`, is refused with `DZ0507`,
"temporary array". Spec §5.3 refuses only a literal. `= a` and `= a[..]` are accepted.

| Where | |
|---|---|
| `crates/dz_check/` | the temporary-array check for `&` of an array |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
