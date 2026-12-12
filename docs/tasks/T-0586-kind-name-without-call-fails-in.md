---
id: T-0586
title: `Kind::name` without a call fails in the C backend
milestone: none
status: open
kind: feature
area: codegen
---

Spec §5.5 and §7.4 describe `Kind::name`. Written without a call, it is refused by the C
backend: `DZ0801`, "the type query `name`: the C backend does not build this yet".

| Where | |
|---|---|
| `crates/dz_c/` | type queries; `DZ0801` |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
