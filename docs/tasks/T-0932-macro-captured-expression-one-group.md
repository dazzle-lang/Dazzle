---
id: T-0932
title: A macro's captured expression is one group
milestone: M12
status: done
kind: bug
area: macros
filed: 2026-12-23
---

With `pattern { ( $a: expr ) }` and `expand { $a * $a }`, `sq!(1 + 2)` was `1 + 2 * 1 + 2`, 5, without
a word. The rule is D-0183's.

## Done (2026-12-23)

r355. `Binding::Tokens` (`crates/dz_macro/src/matcher.rs`) says whether it is an `expr`, and
`Writer::expr` (`template.rs`) writes one between brackets unless it `stands_alone`: a name, a literal
or a group with the fields, calls, indexes and `^`s after it. The brackets are zero-width at the
capture's two ends, so a diagnostic and `#expr_text` still show the caller's text. Each element of a
repeated `expr` is written so. One that begins with `..` is left alone: a spread is only one where it
is written.

Tests: `tests/run/macros` (`grouped`), `tests/expand/grouped.dz`, two unit tests in `template.rs`.
