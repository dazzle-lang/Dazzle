---
id: T-1577
title: What is taken out of a list a function filled and gave back outlived its memory
milestone: M12
status: done
kind: bug
area: flow
filed: 2026-12-29
---

`let mut v = fill(List<List<String>>())`, where `fill` pushes to the list it is given and returns it, and then `return v.pop() or …`: the element was in the region of the function that made the empty list, and was read after that
region was gone. In safe code, and in 0.6.0. Eleven of eighteen small programs ended in an access violation: the list by itself, as a field, as an optional, in a tuple, in a `Box`, given twice.

Found on 2026-12-30 by `tools/fuzz_place.py`, seed 2183.

## Why

The region check knows of a container made empty in the body that only its own array is in the region: an element is there once it is stored there. A function of the program's own that is *lent* the container may have stored more, and
that was followed (`Regions::built_into`). One that is *given* it, by value, may do so too, and hand it back, and there the container was still counted as empty. It no longer is once such a call has it. The proposer keeps what is
taken out of it off the region as well.

## Where the code is

| What | Where |
|---|---|
| The region check's side | `region_clauses` in `crates/dz_flow/src/ties/body/regions.rs` |
| The proposer's side | `came_filled` in `crates/dz_flow/src/placement/escapes.rs` |
| The test | `tests/run/filled_and_given_back` |
