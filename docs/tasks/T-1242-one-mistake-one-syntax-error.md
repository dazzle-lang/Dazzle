---
id: T-1242
title: Common mistakes gave several syntax errors, and none said what to write
milestone: M22
status: done
kind: bug
area: parser
filed: 2026-12-25
---

The tools audit of 2026-12-25 (WT-07, 08, 09, 17, 24, 25, 26). A line that begins with `&&`, `while let`, `if let U::V(x)`, `<const N: usize>`,
`Self::Money`, `=` for `==`, `case Eq => …`, an arm with no `{` and a string with no `"` each gave two to twenty-two errors, or one that
named a token and not the way out.

## Where the code is

| What | Where |
|---|---|
| a line that begins with an operator, `while let`, `=` where a value is wanted | `crates/dz_parse/src/stmt.rs`: `goes_on`, `parse_while`, `not_an_assignment` |
| arms, `=>`, `if let` of a variant | `crates/dz_parse/src/expr.rs`: `parse_switch_case`, `parse_arm_body`, `at_variant_in_if_let` |
| a missing `{` or `}` | `crates/dz_parse/src/lib.rs`: `open_brace`, `closes_more_than_it_opens`; `item.rs`: `at_body`, `at_next_declaration` |
| a string that is not closed | `crates/dz_parse/src/lib.rs`: `closed_in_text` |
| `<const N>`, `Self::Money` | `item.rs`, `parse_generics`; `ty.rs` |

**Done** (2026-12-25). Each is one error that names what to write.

- **A brace left out.** Where a `{` is missing at the end of a line and the file has more `}` than `{`, the body is read as one: the line's
  statements and its `}` were each an error. The other way round, a file with too few `}` ends a body at a declaration it cannot hold, and an arm
  at the next `case`. Both are asked only once something is wrong, so no valid file is read otherwise.
- **`=` where a value is wanted** is `DZ0209` and the help says `==`, in a condition, in parentheses, in `return`, in a struct literal and in
  `assert(a = b)`. In any other call `a = b` keeps `DZ0224`, an argument by name spelt as it was once, whose help now names `==` too.
- **`=>`** and an arm with no `case` are said once for a `switch`, whose arms are written alike.

The audit's mutants, its programs with one thing broken in each (`tools/mutate.py` of that audit, seeds 1 and 7, 14 of each kind): the five
kinds below gave up to 33 errors for one mistake and now give one, with three exceptions in 140.

| Left out or written wrong | Errors before, seeds 7 and 1 | Now |
|---|---|---|
| a `{` | 0 to 13 | 0 or 1 |
| a `}` | 1 to 33 | 1, once 2 |
| `==` as `=` | 1 to 8 | 1, twice 2: the assignment was valid as a statement |
| `{` as `=>` | 2 to 18 | 1 |
| a string's closing quote | 2 | 1 |

Tests: `tests/errors`: `line_begins_with_an_operator`, `habit_while_let`, `habit_if_let_variant`, `constant_type_parameter`,
`assoc_type_through_self`, `equals_for_equality`, `habit_fat_arrow`, `switch_arms_without_case`, `brace_left_out_of_an_arm`,
`closing_brace_left_out_of_an_arm`, `brace_left_out_of_a_function`, `closing_brace_left_out_of_a_union`, `unclosed_string_in_a_call`. A file there may now have
`// says:` lines, words its messages must have.
