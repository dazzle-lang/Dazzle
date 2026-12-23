---
id: T-0952
title: `drop` runs on moved-from values in the cases T-0618 missed
milestone: M22
status: done
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A9: **high**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

A consuming `for`, `for` bindings moved in the body, a pack's spread, `spawn`'s arguments.

**Done** (2026-12-23): A value that is moved out of a place is dropped by what took it alone. `reset` leaves a moved
place at its type's defaults, and an unflagged drop then ran the program's `drop` on those: `~777`
for a `struct` whose field starts at 777. The binding of a `for`, a pattern's, a tuple's parts under
a spread and a thread's arguments are now registered as every other local is (`drop_local`), with a
flag where the body moves them. A `for` that consumes an array counts what its passes took, and the
drop at its end is of the rest, last first as a whole array's.

`tests/run/moved_never_dropped`.

## Where the code is

| What | Where |
|---|---|
| a binding's drop | `crates/dz_c/src/lower.rs`, `bind_element`, `drop_local`, `clear_flag` |
| what a loop left | `crates/dz_c/src/lower.rs`, `PARTS`, `taken` in the `for` over an array |
