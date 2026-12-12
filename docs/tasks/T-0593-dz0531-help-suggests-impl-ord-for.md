---
id: T-0593
title: DZ0531's help suggests `impl Ord for T` where the fix is the bound `T: Ord`
milestone: none
status: open
kind: bug
area: tooling
---

`x > limit` on a `T` with no bound gives `DZ0531`, whose help says "implement it:
`impl Ord for T { … }`". For a type parameter the fix is to add the bound, `<T: Ord>`.

| Where | |
|---|---|
| `crates/dz_check/` | the `DZ0531` help |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
