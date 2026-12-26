---
id: T-1305
title: A walk down a list or a tree with a `(&Node)?` is refused
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

RV-19 of the audit of references and views. `cur = c.next` in a loop was `DZ0436`, "loop provenance exceeded the analysis bound", as each pass makes a longer path,
`a.next@value.next@value`, and none is the last; what the message says to do, a `let` or `unsafe`, does not help. So were a search down a tree, and a `List<&Node>` used as a stack.

## Built

After four passes, or from the second one on where a value may be in more than twelve places, a place that goes on from one it had is taken as anywhere under that one's tie, as a result
`in a@*` is. Whatever ended the exact place ends the wide one: a kill that covers a place under the tie covers the tie or is under it, and a payload's place is widened only where it is
under the tie, or the tie under it. A type's part (`names_a_part`) is not. The places it stands for are dropped, since the paths of a tree of four branches are four times as many at each pass
and a loop inside goes on from every one.

A kill through such a reference is one of the whole tie: `c.next = null` on a walk down `t` is `kills t`.

## Where the code is

| What | Where |
|---|---|
| the widening | `widen`, `Origin::goes_on_from` in `crates/dz_flow/src/ties/body.rs` |
| when | `WIDENED_AFTER`, `WIDENED_OVER`, `loop_body` in `crates/dz_flow/src/ties/body/loops.rs` |
| the tests | `tests/flow/walk_down_a_tree.dz`, `tests/run/walk_down_a_tree` |
