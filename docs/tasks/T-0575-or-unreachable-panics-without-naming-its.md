---
id: T-0575
title: `or unreachable` panics without naming its line
milestone: none
status: open
kind: bug
area: runtime
---

Spec §9.4 says `x or unreachable` panics naming the line. It prints only
`panic: reached code marked unreachable`, in debug and release builds: the runtime's
`dz_unreachable()` takes no location.

| Where | |
|---|---|
| `crates/dz_c/` | the runtime's `dz_unreachable`, and the lowering that calls it |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
