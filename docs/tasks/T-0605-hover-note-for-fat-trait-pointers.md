---
id: T-0605
title: Hover's note for fat trait pointers and `own` fields is not built
milestone: none
status: done
kind: feature
area: editor
---

Spec §17.4, item 2, says hover notes a fat trait pointer or an `own` field. `dz_lsp` has no
such note, and no task tracked it. §17.4 now lists it as not built.

| Where | |
|---|---|
| `crates/dz_lsp/src/ide.rs` | hover |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## Done (2026-12-14)

With T-0071's layouts, in `Query::memory_notes` (`crates/dz_lsp/src/ide.rs`): a local, a
parameter or a field whose type is a pointer to a trait says "two words: the value's address
and its trait's table" (one word for a thin trait, as `^Allocator`, read from its layout), and
an `own` field says "own: one pointer, and `Owner` owns what it points at: its `drop` frees it,
so the struct moves and is not copied". Tested by
`hover_on_a_reference_to_a_trait_says_it_is_two_words` and
`hover_on_an_own_field_says_its_struct_owns_what_it_points_at` in `crates/dz_lsp/tests/ide.rs`.
§17.4 no longer lists it as not built.
