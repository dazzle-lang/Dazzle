---
id: T-0590
title: One mistake gives two errors in three places
milestone: none
status: open
kind: bug
area: tooling
---

Invariant 6: one diagnostic per mistake. Each of these gives a second error that follows from
the first:

- `let h = half(7)`, where `half` is `!-> i32`, then `println!("{}", h)`: `DZ0510`, then
  `DZ0527` "`!-> i32` does not implement `Format`".
- `println!("{}", max!(hp, "seven"))`: `DZ0514`, then "`void` does not implement `Format`".
- `xs.get(0) == null`: `DZ0501` and `DZ0514` on the same token.

| Where | |
|---|---|
| `crates/dz_check/` | a binding or expression whose type is already an error should not be checked again |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
