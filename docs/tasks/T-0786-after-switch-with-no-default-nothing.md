---
id: T-0786
title: After a `switch` with no `default`, the "nothing matched" path is ignored
milestone: M5
status: done
kind: bug
area: flow
---

From the audit of 2026-12-22, [AUD-03](../audit-2026-12-22.md#aud-03): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**What was done (2026-12-22).** Three places took such a `switch` for exhaustive. The checker gave
one whose every arm jumps the type `Never`, so whatever followed was unreachable to every later
check; it is `void` now, as an `if` with no `else` is. The definite-return walk and the ties walk
take the path past the arms as one more branch, by `Body::switch_may_skip` in `dz_hir`. A `bool`
with both labels written out leaves no such path. The other walks the audit names (`placement.rs`,
`no_heap.rs`, `storing.rs`, `release.rs`) list a `switch`'s blocks and ask nothing of the path past
them, so they were right.

Programs that were accepted are refused, by rules the spec already had (§10.3). Tests:
`tests/flow/switch_that_matches_nothing.dz`, `missing_return_past_a_switch.dz`, and their pair,
`switch_that_always_matches.dz`. A `switch` used as a value with nothing matching is T-0805.

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/lib.rs`, about line 1193
- `crates/dz_flow/src/ties/body.rs`, about line 6655
