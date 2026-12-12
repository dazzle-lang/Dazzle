---
id: T-0573
title: A `(&T)?` is two words in C where the spec makes it one pointer
milestone: none
status: open
kind: bug
area: codegen
---

Spec §9.3 and D-0138 say an optional reference, `(&T)?`, is one pointer, null meaning absent.
The C backend writes `{ bool has; T* value; }`, as for any other optional: twice the size, in
every struct and list that holds one.

| Where | |
|---|---|
| `crates/dz_c/` | how an optional type is laid out |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
