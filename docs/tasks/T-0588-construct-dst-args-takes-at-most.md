---
id: T-0588
title: `construct(dst, args...)` takes at most one value
milestone: none
status: open
kind: bug
area: stdlib
---

Spec §14.3 writes `construct(dst, args...)`. The compiler accepts `construct(dst)` and
`construct(dst, value)`; a third argument is `DZ0504`. Either the spec's spelling or the
intrinsic changes.

| Where | |
|---|---|
| `crates/dz_check/` | the `construct` intrinsic's signature |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
