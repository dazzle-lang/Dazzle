---
id: T-0285
title: DZ0424 on a type's part does not say which type: it names m_entries[*]
milestone: M19
status: open
kind: feature
area: checker
---

Two calls of a `parallel` block that conflict over one component are reported as
`w.m_sets.m_entries[*]`, the private field behind `TypeMap`, with nothing saying which
component. The message should name the type: `w@[Velocity]`. DZ0413, DZ0414 and DZ0415 on a
type's part spell it the same way.

## Where the code is

| Piece | Location |
|---|---|
| A part as a step | `Index::Type`, `Index::Generic` (`crates/dz_flow/src/ties.rs`): a hash, which would need the type kept beside it |
| Spelling a place | `render` in `crates/dz_flow/src/ties/report.rs` |
