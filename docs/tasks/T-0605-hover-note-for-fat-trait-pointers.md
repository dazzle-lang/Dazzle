---
id: T-0605
title: Hover's note for fat trait pointers and `own` fields is not built
milestone: none
status: open
kind: feature
area: editor
---

Spec §17.4, item 2, says hover notes a fat trait pointer or an `own` field. `dz_lsp` has no
such note, and no task tracked it. §17.4 now lists it as not built.

| Where | |
|---|---|
| `crates/dz_lsp/src/ide.rs` | hover |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
