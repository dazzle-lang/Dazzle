---
id: T-1204
title: `P::size` is refused where `P` has a field called `size`
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-24
---

Found by the audit of valid programs, 2026-12-24 (VS-03). A struct with a field `size`, `name` or `align` had no
such query: `P::name` was "a field, not a value". A field is reached through a value, `p.size`, and never
through the type, so the two do not meet.

**Done** (2026-12-24). A path looks past fields, `Symbol::path_member`. A type's own constant or function of the name
still wins. `P::hp` for a field `hp` is `DZ0305`, and says that it is a field and how to read it.

## Where the code is

| What | Where |
|---|---|
| what a path can name | `crates/dz_resolve/src/lib.rs`, `path_member` |
| the check of a path's members | `crates/dz_resolve/src/walk.rs`, `check_members` |
| the query | `crates/dz_check/src/check/generics.rs`, `path_type_query` |

Tests: `tests/run/field_named_as_a_query`; `tests/errors/field_through_a_type`.
