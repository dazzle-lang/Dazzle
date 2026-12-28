---
id: T-1489
title: "`dz fmt` moved a comment written after a doc comment or an attribute into the body"
milestone: M22
status: done
kind: bug
area: fmt
filed: 2026-12-27
---

Found 2026-12-27 by the audit of tools: comments and line breaks put in at random over `tests/run`, `examples`, `std` and
the audit's own programs, 5,300 files, each held to the same tree, the same comments in the same order, and a second pass that
changes nothing. This was the one mistake found.

```dz
/// Doc.
// SAFETY: a note about all of it.
pub struct A {
    pub a: i32
}
```

came out as

```dz
/// Doc.
pub struct A {
    // SAFETY: a note about all of it.
    pub a: i32
}
```

The same for a function, a trait, an `impl`, a field or a statement, and after `#[inline]` as after `///`. For a variant of an
`enum` or a `union` the comment went above the doc comment.

## Cause

`prologue` printed the comments before the first doc comment, then the docs and the attributes, and nothing between them or
after them. The next that printed comments was the body.

**Done:** `docs_and_attrs` prints each comment where it is written, among the docs and attributes and after the last of them. The
variants and statements, which printed their docs by copies of the same lines, go through `prologue` too.

## Where the code is

| What | Where |
|---|---|
| docs, attributes and the comments among them | `docs_and_attrs`, from `prologue`, in `crates/dz_fmt/src/lib.rs` |
| the test | `a_comment_after_a_doc_comment_stays_above_the_declaration` in `crates/dz_fmt/tests/fmt.rs` |
