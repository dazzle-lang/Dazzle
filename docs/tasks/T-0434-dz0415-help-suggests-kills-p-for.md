---
id: T-0434
title: DZ0415's help suggests kills p[*] for a pointer to a struct, which DZ0562 refuses
milestone: none
status: done
kind: bug
area: ownership
---

**A help that points at a spelling the checker refuses.** Found writing the channel (T-0296,
2026-12-06). A free function that destroys what a `^mut` parameter points at:

```dz
fn channel_free<T>(state: ^mut ChannelState<T>) {
    unsafe {
        destroy(state[0])
    }
}
```

is `DZ0415` ("`channel_free` kills `state[*]`, and its `kills` clause does not say so"), whose
help says "the body needs `kills state[*]`". Writing that clause is `DZ0562`: "`ChannelState<T>`
has no elements". So no clause is accepted, and the only way out was to move the destroy
into the `drop` that called it.

To do: decide what a `kills` clause names for the pointee of a pointer parameter (§6.7), and
make the two agree: either `state[*]` names it, as the flow pass already says, and the path
check accepts it on a pointer to a non-container, or the flow pass names it as the path check
spells it, and its help says that. Add the case to `tests/flow/` and, for the clause, to the
typed/typeerrors pair.

## Where the code is

| What | Where |
|---|---|
| The kill reported, and its help | `KILL_NOT_DECLARED` in `crates/dz_flow/src/ties/report.rs` |
| The clause's path refused | "has no elements" (`DZ0562`) in `crates/dz_check/src/ties.rs` |
| The code that met it | `Sender`'s and `Receiver`'s `drop`, `crates/dz_project/src/std/sync/` |

**Decided 2026-12-06 (the user):** **`state[*]`**, accepted on a pointer to a value that is not a container, as the help already teaches.

**Done 2026-12-10 (r239).** The clause check takes a raw pointer's `[*]` as the value behind it when that has no elements (`walk` in `crates/dz_check/src/ties.rs`); `tests/flow/kills_through_a_pointer.dz` and the typed/typeerrors pair pin it.
