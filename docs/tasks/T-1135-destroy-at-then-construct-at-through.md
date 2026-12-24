---
id: T-1135
title: `destroy(at)` then `construct(at, …)` through a `&mut T`
milestone: M22
status: done
kind: feature
area: checker
filed: 2026-12-24
---

Decided by the owner on 2026-12-24, from the leak fixes (T-1110). In `unsafe`, `destroy(at)` followed by `construct(at, …)` with `at: &mut T` is allowed: the place is empty between the two, and is whole again after. A way out between them, a `return`, a failure or the end, leaves the caller's value destroyed and is refused.

## Built

Two walks hold it. The ownership walk (`crates/dz_flow/src/lib.rs`) keeps the parameter among what has been moved from the `destroy` to the `construct`, whose value is made before the place counts as filled: so a join of a branch that filled it and one that did not is empty, as a move on one path is. Each block, `return`, `break` and `continue` then asks what it leaves empty. The ties walk ends every other view of the value, and tells the caller of an assignment.

**Chosen where the task was silent**, each to be allowed later if wanted:

- Only a parameter, not a local reference nor a closure's: `let at = &mut s; destroy(at)` leaves `s` readable by name.
- Both in one block: an `unsafe` block that ends with the place empty is refused, though another may fill it.
- Only `destroy`. After `move_out(at)` a `construct` is still refused; `replace` is that, and is safe.

## Where the code is

| What | Where |
|---|---|
| the place empty, and the ways out | `emptied`, `leaves_empty`, `referred_to` in `crates/dz_flow/src/lib.rs` |
| the views it ends, and what the caller is told | `emptied` in `crates/dz_flow/src/ties/body/moves.rs` |
| the tests | `tests/run/destroy_then_construct`, `tests/errors/destroy_leaves_nothing.dz` |
