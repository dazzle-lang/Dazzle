---
id: T-1575
title: What is taken out of a value nothing holds outlives the memory it is in
milestone: M12
status: done
kind: bug
area: flow
filed: 2026-12-29
---

`make().pop()`, where `make` returns a `List<String>`, gave a `String` in the region of the function that made the call, and nothing followed it from there: pushed to a `static`, returned, or stored in a list
declared further out, it was read after the region was gone. In safe code, and in 0.6.0. Nine of twelve programs that take something out of a temporary (`pop`, `remove`, an element's field, a list in a list, from a method
of the program's own) ended in an access violation.

The same gap was in what a function must say (`DZ0421`): `return (l.pop() or List<String>()).pop()` gave away memory of `l`, an input, and no clause was asked for, so the caller did not know either.

Found on 2026-12-29 by a program written to try where a list built in a block goes.

## Why

A call whose result is `in self@home` is in the regions of its receiver. Both walks, the region check's and the one that asks for clauses, read those from the *local* the receiver is a path of. A receiver that is itself a call,
an `or`, an `if` or a literal is under no local, so it had none. Its own value says which regions it is in, and is read now. Nothing changes for a receiver that a local holds. The proposer had `lets_go` for what is taken out of a
local container, and nothing for a temporary: it follows the call's result now, and keeps the region where that stays.

`tools/fuzz_place.py` takes elements and fields out of any expression since, not only out of places.

## Where the code is

| What | Where |
|---|---|
| The region check's side | `regions_held` in `crates/dz_flow/src/ties/body/regions.rs` |
| The proposer's side | `taken_from_unheld` in `crates/dz_flow/src/placement/escapes.rs` |
| The clauses' side | `homes_of_receiver` in `crates/dz_flow/src/ties/body/homes.rs` |
| The tests | `tests/run/taken_from_temporary`, `tests/errors/taken_from_a_temporary.dz` |
