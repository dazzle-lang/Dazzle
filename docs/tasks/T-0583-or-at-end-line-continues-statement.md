---
id: T-0583
title: A `?` or `>>` at the end of a line continues the statement onto the next
milestone: none
status: done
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

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

The lexer keeps both on its list of tokens that continue a line: `?` for Rust's `f()?`, which
the parser reports with its fix, and `>>` for a shift. Neither can be told apart there. The
parser can: a statement's end is asked for only once its expression is whole, and by then a
consumed `?` ended a type, since Dazzle has no infix `?`, and a consumed `>>` closed two type
argument lists, since a shift takes its operand first. So a statement ends after either when a
line ends after it in the file, as it did after an open range's `..` (T-0051), and §2.2's rule
that `>` ends a type's line holds for `>>`, which is two of them. `a >>` at a line's end still
continues the shift. `a_type_ending_in_a_question_mark_or_two_closing_angles_ends_its_line`
in `crates/dz_parse/tests/parse.rs` holds both, and the shift.

Struct fields ended their lines already.

| Where | |
|---|---|
| `crates/dz_parse/src/lib.rs`, `prev_hid_line_end` | which consumed tokens hid a line's end |
| `crates/dz_parse/src/stmt.rs`, `expect_statement_end` | where it is asked |
| `crates/dz_lex/src/token.rs`, `suppresses_following_terminator` | the lexer's list, unchanged |
