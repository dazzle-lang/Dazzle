---
id: T-0591
title: DZ0424's note says every `Rc<T>` is one place, against §14.5's birthplaces
milestone: none
status: open
kind: bug
area: tooling
---

`DZ0424`'s note says "any two `Rc<Player>`s may hold one value, so the check takes every
`Rc<Player>` as one". Two `Rc<Player>`s made on different lines are accepted side by side, as
spec §14.5 (D-0164) says. The note should say the two handles may share a birthplace. Its
label, "through a handle of its own", also reads oddly for a handle passed as `&mut`.

| Where | |
|---|---|
| `crates/dz_check/src/threads.rs` | the `DZ0424` diagnostic |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
