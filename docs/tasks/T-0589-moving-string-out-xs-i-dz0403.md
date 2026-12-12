---
id: T-0589
title: Moving a `String` out of `xs[i]` is DZ0403 where §6.4 names DZ0402
milestone: none
status: open
kind: bug
area: tooling
---

Reading a `String` by value out of a list element, `let first = names[0]`, is refused with
`DZ0403` ("`first` would be a copy of a `String`, which is not plain data"). Spec §6.4 names
`DZ0402` for it. One of the two is wrong; the codes are stable, so it is the spec's text or
the check's choice of code.

| Where | |
|---|---|
| `crates/dz_check/` | where a non-plain element read by value is refused |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
