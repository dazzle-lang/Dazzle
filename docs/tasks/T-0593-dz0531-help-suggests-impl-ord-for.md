---
id: T-0593
title: DZ0531's help suggests `impl Ord for T` where the fix is the bound `T: Ord`
milestone: none
status: done
kind: bug
area: tooling
---

`x > limit` on a `T` with no bound gives `DZ0531`, whose help says "implement it:
`impl Ord for T { … }`". For a type parameter the fix is to add the bound, `<T: Ord>`.


Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

An operator on a type parameter that has no bound for it is still `DZ0531`, and its help now
says to bound it, `T: Ord`, since a type parameter gets a trait by its bound and not by an
`impl` (§8.2). A named type still gets `impl Ord for T`. An associated type keeps the old help
too: its bound is written in its trait, which the help for a member already says (§8.5).
`typeerrors`' `unbounded_compared` holds it.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs`, `operator_needs_trait` | the help, by the operand's type |
