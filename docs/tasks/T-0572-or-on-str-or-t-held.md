---
id: T-0572
title: `or` on a `(&str)?` or `(&[]T)?` held in a local or a parameter needs `unsafe`
milestone: none
status: open
kind: bug
area: ownership
---

Spec §5.3 and §5.6 say `or` gives back the view an optional holds, in safe code. For a
`(&str)?` or a `(&[]T)?` held in a local or a parameter, `s or return` is refused with
`DZ0418`, "this pointer has no tie". A `(&i32)?` parameter works, and so does the result of a
tied call used directly (`str::from_utf8(a[..]) or return`).

| Where | |
|---|---|
| `crates/dz_flow/src/ties/` | the provenance an optional view keeps when it is bound to a local |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
