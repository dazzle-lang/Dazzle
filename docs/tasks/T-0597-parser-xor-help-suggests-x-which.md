---
id: T-0597
title: The parser's xor help suggests `^x`, which is not an expression
milestone: none
status: open
kind: bug
area: tooling
---

The parser's help for xor suggests `^x` to take an address, but `^x` does not parse as an
expression.

| Where | |
|---|---|
| `crates/dz_parse/` | the xor help |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
