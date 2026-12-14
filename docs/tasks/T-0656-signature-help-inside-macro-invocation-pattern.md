---
id: T-0656
title: "Signature help inside a macro invocation: the pattern, with the part the cursor is in"
milestone: M9
status: open
kind: feature
area: editor
---

T-0028's third piece. Inside a call, signature help shows the function's parameters with the
one being typed highlighted; inside a macro invocation it shows nothing. It should show the
macro's `pattern`, as declared, with the part the cursor is in highlighted, the way
`#machine ButtonState(…) { … }` would read `$name: ident ( $params: [,]Param ) { $states:
[]State }` with `$states` lit between two states.

Where the cursor is in the pattern is already worked out for completion:
`dz_macro::next::next_at` matches the invocation's tokens before the cursor with an `Eof`
standing for it, and records what the matcher tests there (`Matcher::probe`, `Found`). What
is missing is *which pattern element* those tests belong to. Record the element (its index
in the pattern, or a path through groups and rules) alongside each word and fragment in
`Found`, and the capture whose fragment runs to the cursor (`Found::inside`).

The label needs the pattern's text. `MacroDecl` keeps the body's span, not the pattern's:
either keep a span per `PatElem` in the parser (`crates/dz_parse`, where `macro` is parsed)
or write the pattern back from its elements, as the formatter does (`crates/dz_fmt`). Then
`Signature`'s parameter ranges are the captures' ranges in that label.

Test it as completion is tested: in `crates/dz_macro/src/next.rs` over positions, and in
`crates/dz_lsp/tests/macros.rs` on `tests/run/machine`.

| What | Where |
|---|---|
| Where the cursor is in a pattern | `crates/dz_macro/src/next.rs`: `next_at`; `crates/dz_macro/src/matcher.rs`: `probe`, `Found` |
| Signature help | `crates/dz_lsp/src/ide.rs`: `signature_help`, `Signature` |
| The completion that uses the same position | `crates/dz_lsp/src/ide.rs`: `Query::macro_next`, `completion` |
