---
id: T-0583
title: A `?` or `>>` at the end of a line continues the statement onto the next
milestone: none
status: open
kind: bug
area: language
---

Spec §2.2 says only an infix or prefix operator at the end of a line continues the statement.
A type ending in `?` or `>>` does too:

```dz
fn main() {
    let mut x: i32?
    x = 5                          // DZ0201 here
}
```

and `let mut xs: List<Box<Node>>` followed by a statement on the next line is the same. The
lexer's `suppresses_following_terminator` lists `Question`, and `>>` is read as a shift.

| Where | |
|---|---|
| `crates/dz_lex/` | `suppresses_following_terminator` |
| `crates/dz_parse/` | a `>>` closing two generic argument lists at the end of a line |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
