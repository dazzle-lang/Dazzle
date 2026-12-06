---
id: T-0285
title: DZ0424 on a type's part does not say which type: it names m_entries[*]
milestone: M19
status: done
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

**Done 2026-12-06.** A place in one type's part is spelled by its key where the type is known:
`m@[Position].x` for a part a call reached through `get_mut`, `w@[List<Position>]` for one a
place ends in, as two queries' conflict is found. A part's step keeps only a hash of the type,
so the ties check keeps the type each hash was made from, per thread (`KEY_TYPES`, `key_type`
in `crates/dz_flow/src/ties.rs`), and `tie_path_held` in `ties/report.rs` matches the
type's keyed tie against the place. `a_type_part_is_named_by_its_key` in
`crates/dz_driver/tests/errors.rs` pins both spellings.
