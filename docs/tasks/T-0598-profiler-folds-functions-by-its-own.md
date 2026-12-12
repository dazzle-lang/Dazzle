---
id: T-0598
title: The profiler folds functions by its own rule, not by what the C compiler inlines
milestone: none
status: open
kind: design
area: tooling
---

Spec §16.7 says the profiler folds into its caller the functions the C compiler inlines. The
profiler's own output says "a function of under 40 expressions, or `#[inline]`", and folds
them in debug builds too. Decide which is right and make the other match.

| Where | |
|---|---|
| `crates/dz_c/` | the profiled build's instrumentation |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
