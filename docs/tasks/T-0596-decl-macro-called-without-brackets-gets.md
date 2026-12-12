---
id: T-0596
title: A `decl` macro called without brackets gets DZ0201, not DZ0610
milestone: none
status: open
kind: bug
area: tooling
---

A `decl` macro invoked as `g! x` is refused with the parser's `DZ0201`; the comment in
`codes.rs` says that is `DZ0610`'s case.

| Where | |
|---|---|
| `crates/dz_diag/src/codes.rs` | `DZ0610` |
| `crates/dz_parse/` | the `!` invocation of a `decl` macro |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
