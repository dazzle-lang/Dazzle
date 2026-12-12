---
id: T-0591
title: DZ0424's note says every `Rc<T>` is one place, against §14.5's birthplaces
milestone: none
status: done
kind: bug
area: tooling
---

`DZ0424`'s note says "any two `Rc<Player>`s may hold one value, so the check takes every
`Rc<Player>` as one". Two `Rc<Player>`s made on different lines are accepted side by side, as
spec §14.5 (D-0164) says. The note should say the two handles may share a birthplace. Its
label, "through a handle of its own", also reads oddly for a handle passed as `&mut`.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

The note `DZ0424`, `DZ0420`'s kill through a shared handle, a `parallel for` pass reading an
`Rc` whose elements the passes write, and a lent argument reached through one gave the reason
D-0164 replaced. They now share one, `shared_note`: two `Rc<T>`s hold one value only if they
may come from one `Rc<T>(…)`, and these may: one a clone of the other, or both kept where
every handle is taken as any other, a struct's field, a container, a tuple or a type
parameter. That holds for `tests/errors/parallel_rc_write_beside_read.dz`, whose two
`Sprite.texture`s were made apart and share the field; its header now says so. A pass that
writes an `Rc`'s value keeps its own note, which is right: that check takes every `Rc` of a
type as one.

The label "through a handle of its own" is "`resize` writes the value of an `Rc<u32>`", and the
help "an `Rc`, one it is given or one it reaches itself": the write is found in the callee's
body, at the call, so the walk does not know which.

| Where | |
|---|---|
| `crates/dz_flow/src/ties/report.rs`, `shared_note` | the note, in four places |
| `crates/dz_flow/src/ties/report.rs`, `parallel_handle_conflict` | `DZ0424`'s label and help |
