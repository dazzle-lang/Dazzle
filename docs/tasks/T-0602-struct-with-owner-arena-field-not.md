---
id: T-0602
title: A struct with an owner-arena field is not laid out like the C struct of its fields
milestone: none
status: done
kind: design
area: codegen
---

Spec §7.3 (D-0085) says a struct is laid out as C lays out the same fields. A struct with an
owner-arena field has a hidden arena slot before that field (`arena_fields`, T-0120), so it is
not. Either the spec says so, as it now does for a `virtual` struct's table pointer, or the
slot moves.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-13)

The user's calls (2026-12-12): no `#[repr(C)]`, since a struct already has C's layout and is
never reordered (D-0085); the spec names both hidden fields; a struct passed to C holds no
arena pointer; and a warning for wasted padding, as tooling.

- **§7.3 names both** (r264): the table pointer of a struct with a `virtual` method, and the
  owner-arena pointer just before a field that keeps its elements in one, which only a
  struct with no base and no derived type has. A C struct mirroring a Dazzle struct writes
  them; `T::size` counts them.
- **No arena pointer in a struct C sees**: nothing the compiler can see crosses to C before
  `#[export]` (a mirror is written by hand, and an arena field is a `List`, which no C header
  holds), so the rule is written into T-0083, to be built with the export surface.
- **The padding warning** is T-0623, written to be built without a question.

| Where | |
|---|---|
| `docs/spec/07-declarations.md`, §7.3 Layout | the hidden fields |
| `crates/dz_c/src/lib.rs`, `arena_fields` | which structs hold an arena pointer |
| `docs/tasks/T-0083-*.md`, `docs/tasks/T-0623-*.md` | what is left |
