---
id: T-0594
title: DZ0004 points a user recipe named `libc` at `binary_heap.dz` as std's
milestone: none
status: open
kind: bug
area: tooling
---

A project recipe named `[cpp.libs.libc]` clashes with std's own (`DZ0004`, "library `libc` has
two recipes"), which is right, but "first declared here" points at
`<std>/collections/binary_heap.dz:1:1`, not at std's recipe.

| Where | |
|---|---|
| `crates/dz_project/` | where std's recipes get their spans |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
