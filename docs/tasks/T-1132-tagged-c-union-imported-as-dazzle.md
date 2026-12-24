---
id: T-1132
title: A tagged C union is imported as a Dazzle union
milestone: M22
status: done
kind: feature
area: interop
filed: 2026-12-24
---

From [GAME-37](../audit-game-2026-12-24.md#game-37), answered by the owner on 2026-12-24.

Decided in D-0237: **A recipe names a C union's tag, and it is imported as a Dazzle union**, read with `switch` and no `unsafe`. The recipe says which value of the tag means which member. A value the recipe does not name has a case of its own, since C may add one.

## Where the code is

| What | Where |
|---|---|
| the key read, per target too | `crates/dz_project/src/native_keys.rs`, `tags_key`; `CppLib::tags` |
| an entry held to the header | `crates/dz_project/src/lib.rs`, `tagged`, giving `Trust::tags`; `dz_cppimport`'s `Header::member`, `tag_type` and `constant` |
| which fields an anonymous union holds | `crates/dz_cppimport/src/clang/records.rs`, `collect_fields`; `Field::in_union`, `FieldSig::in_union` |
| the types, and what their tag vouches for | `crates/dz_check/src/lib.rs`, `TypeTable::foreign_tags`, `tag_vouches_for`, `tag_inside`, `tag_guards` |
| the `switch` | `crates/dz_check/src/check/tagged.rs` |
| writes in `unsafe` | `crates/dz_check/src/check/places.rs`, `refuse_tagged_write`; `aggregates.rs` for a literal |
| a view of a member ends with the whole | `dz_flow`: `moves_memory` in `ties/body.rs`, `collect_ties` in `ties.rs`, `field` in `ties/body/places.rs` |
| a literal zeroed whole | `crates/dz_c/src/lower/literals.rs`, `struct_lit`; `default_is_zero` in `glue.rs` |
| what C calls a struct with no name | `crates/dz_c/src/types.rs`, `c_struct_name` |

**Done** (2026-12-24). The `switch` becomes one on the tag, as a number, whose arms begin with a `let` of the
member, so no phase after the checker knows of it but for the rules above. Found on the way, and fixed here:

- A `bool` in an anonymous union inside a C struct was read with no `unsafe`, since the importer gave the
  struct the union's members and said nothing of it (T-0380's rule, missed).
- A C struct with no name, `struct { float r; } circle;`, taken whole, as `case circle(c)` does, did not
  compile: the output defined one of its own, which is another type to C. It is `__typeof__` of the field now.

Tests: `tests/run/c_tagged_union`; `tests/run/interop.rs`, `a_tagged_c_union_is_switched_on_by_its_tag` and
`a_recipes_tags_are_checked_against_the_header`; `dz_lsp`'s `completion_offers_a_tagged_c_union_s_members`.

What is left open is in D-0237.
