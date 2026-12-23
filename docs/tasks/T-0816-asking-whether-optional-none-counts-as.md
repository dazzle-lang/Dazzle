---
id: T-0816
title: Asking whether an optional is `none` counts as moving it
milestone: M5
status: done
kind: bug
area: flow
---

From the audit of 2026-12-22, [AUD-39](../audit-2026-12-22.md#aud-39): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/lib.rs`, about line 1029

**Done** (2026-12-23): the side compared with `none` is read where it is, in both passes that must
agree on it: the one that writes moves (`crates/dz_check/src/moves.rs`) and flow
(`crates/dz_flow/src/lib.rs`). Which side that is, is one question, `Body::asked_if_none`
(`crates/dz_hir/src/lib.rs`). A part of a value nothing holds, `slot().item != none`, is still taken
out, so that the part and the rest are each dropped once (T-0785).

It was also a wrong drop, where the program compiled: `let x = a != none` with nothing after it moved
`a` into the comparison and dropped it there, not at the end of its scope.

`tests/run/optional_asked`: a local, a field, an element and a tuple's part, each asked twice and then
used, with every drop.
