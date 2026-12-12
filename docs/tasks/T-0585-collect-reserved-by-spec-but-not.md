---
id: T-0585
title: `collect` is reserved by the spec but not by the compiler
milestone: none
status: open
kind: bug
area: language
---

Spec §2.7 and §9.9 list `collect` as reserved. `let collect = 1` compiles. Either reserve it,
or take it out of the spec if the plan for it changed.

| Where | |
|---|---|
| `crates/dz_lex/` | the keyword and reserved-word lists |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
