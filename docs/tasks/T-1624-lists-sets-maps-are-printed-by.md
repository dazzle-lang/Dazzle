---
id: T-1624
title: Lists, sets and maps are printed by what they hold
milestone: none
status: done
kind: feature
area: std
filed: 2027-01-01
---

**The owner asked for it, 2026-12-31**, and it was done 2027-01-01 (r556, spec §12.9, `tests/run/containers_written`, `tests/errors/containers_not_written`): `println!("{}", xs)` prints `[1, 2, 3]`, and a map and a set
what they hold, each element by its own `Format`, in the order a loop walks.

Chosen with it, as the plainest: `{1, 2}` for a set and `{key: value}` for a map, no quotes around a text, and a spec's `.N` and `x` given to each element while its width is the whole's.

**Left, as nobody asked**: a slice, an array, a tuple and an optional have no `Format`, so neither has a list of them, and a list of references, `List<&Unit>`, has none either, since a bound is not met by `&Unit`. A `BinaryHeap`,
whose order is its own affair, and a `SlotMap`, whose values are written by `values()` once a slice can be, are not written.

## Where the code is

| What | Where |
|---|---|
| Each `impl Format` | beside its type, `crates/dz_project/src/std/collections/*.dz` |
| The refusal that names what lacks a trait | `by_what_it_holds` in `crates/dz_check/src/bounds.rs`, `bound_unmet` in `crates/dz_check/src/impls.rs` |
