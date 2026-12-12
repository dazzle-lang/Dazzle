---
id: T-0576
title: A `List` index out of range panics at a line in std, not at the caller's
milestone: none
status: open
kind: bug
area: stdlib
---

An out-of-range `List` index panics with `at <std>/collections/list.dz:824:5`, not the
user's line. An out-of-range array index names the user's line. Invariant 5 says error
messages point at user code. The index operator could take a `loc: SourceLocation =
#location` as `push` does, or the panic could report its caller.

| Where | |
|---|---|
| `crates/dz_project/src/std/collections/list.dz` | the index method's bounds check |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
