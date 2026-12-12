---
id: T-0574
title: `(^T)?` is accepted as a parameter type
milestone: none
status: open
kind: bug
area: checker
---

Spec §5.6 and D-0138 (point 5) say an optional pointer is not a type: a `^T` may already be
null. `fn f(p: (^i32)?)` is accepted.

| Where | |
|---|---|
| `crates/dz_check/` | where an optional type is checked |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
