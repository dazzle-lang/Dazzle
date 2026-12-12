---
id: T-0602
title: A struct with an owner-arena field is not laid out like the C struct of its fields
milestone: none
status: open
kind: design
area: codegen
---

Spec §7.3 (D-0085) says a struct is laid out as C lays out the same fields. A struct with an
owner-arena field has a hidden arena slot before that field (`arena_fields`, T-0120), so it is
not. Either the spec says so, as it now does for a `virtual` struct's table pointer, or the
slot moves.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
