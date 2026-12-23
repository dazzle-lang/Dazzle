---
id: T-0960
title: A plain element of a temporary, as a branch's or `or`'s value passed directly, is refused
milestone: M22
status: done
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A14: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

## Where the code is

| What | Where |
|---|---|
| a value that is C statements of its own | `crates/dz_flow/src/ties/body.rs`, `on_its_own` |

**Done** (2026-12-23): what a branch, a block or an `or` gives is copied or moved out before the
temporaries it was read from end, so it is no longer in them. The check already said so of a
block's locals, and here only of a value kept by a `let`; an argument asked where it was.

`let y = { list()[0] }` with no type stays `DZ0413`, as `let y = list()[0]` is `DZ0407`: with no
type wanted, the element is a reference into the list, read by the `let` after it. `let y: i32 = …`
is accepted.
