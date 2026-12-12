---
id: T-0597
title: The parser's xor help suggests `^x`, which is not an expression
milestone: none
status: done
kind: bug
area: tooling
---

The parser's help for xor suggests `^x` to take an address, but `^x` does not parse as an
expression.

## What was done (2026-12-12)

Dazzle has no prefix `^`: a pointer is made from a reference (§5.2, §14.3). The help names
`^^` and the postfix `p^`, and nothing else. `the_xor_help_offers_nothing_that_does_not_parse`
in `crates/dz_parse/tests/parse.rs` holds it.

| Where | |
|---|---|
| `crates/dz_parse/` | the xor help |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
