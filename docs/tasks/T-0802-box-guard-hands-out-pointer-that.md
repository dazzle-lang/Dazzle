---
id: T-0802
title: `Box.guard()` hands out a pointer that outlives the box
milestone: M12
status: done
kind: bug
area: stdlib
---

From the audit of 2026-12-22, [AUD-19](../audit-2026-12-22.md#aud-19): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `std/memory/unguarded.dz`
- `box.dz`, about line 93

**Done** (2026-12-22, r316): as the audit suggests: `Unguarded<T>` is a view struct holding a `(&mut T)?`, tied to the box's `@value`, and `Nullable` has a `view type Guard`. `tests/errors/box_guard_kept.dz`.
