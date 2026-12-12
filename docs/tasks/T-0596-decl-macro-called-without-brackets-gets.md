---
id: T-0596
title: A `decl` macro called without brackets gets DZ0201, not DZ0610
milestone: none
status: done
kind: bug
area: tooling
---

A `decl` macro invoked as `g! x` is refused with the parser's `DZ0201`; the comment in
`codes.rs` says that is `DZ0610`'s case.


Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

The parser cannot know a macro's kind, and refused `point! Here` as soon as no bracketed group
followed the `!`. Where a statement or a declaration stands, it reads the rest of the line now,
as it reads `#point Here`, and marks the call `ungrouped`; `dz_macro`, which knows the kind,
says `DZ0610` for a `decl` macro, as `codes.rs` says, and for an `expr` or `stmt` macro the
`DZ0201` "expected `(` after `twice!`" the parser gave before. An unknown name is `DZ0601`
alone. Inside an expression the parser still refuses it itself, since a `decl` macro cannot
stand there and reading to the end of the line could take an enclosing call's `)`.
`tests/errors/macro_spelling_ungrouped.dz` holds the three.

| Where | |
|---|---|
| `crates/dz_parse/src/macros.rs`, `parse_macro_call` | an ungrouped `name!` read to the line's end |
| `crates/dz_ast/src/lib.rs`, `MacroCall::ungrouped` | what the parser left to be told |
| `crates/dz_macro/src/lib.rs`, `expand` | `DZ0610` by kind, then the missing group |
