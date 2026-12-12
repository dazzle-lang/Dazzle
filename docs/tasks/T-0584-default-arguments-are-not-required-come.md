---
id: T-0584
title: Default arguments are not required to come last
milestone: none
status: open
kind: bug
area: checker
---

Spec §7.2 says parameters with defaults come after those without. `fn early(a: i32 = 1, b: i32)`
is accepted, and runs.

| Where | |
|---|---|
| `crates/dz_check/` | where a function's parameters are checked |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
