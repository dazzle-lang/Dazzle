---
id: T-0831
title: Literals out of range are changed instead of refused
milestone: M3
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-32](../audit-2026-12-22.md#aud-32): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/lib.rs`, about line 6066

Done 2026-12-23. An integer literal past an `i128` was a parse failure read as 0: it is DZ0502, or its
value where a float is wanted. A float literal its type holds only as infinity is DZ0502, asked of the
finished body, since a later use may still type it (`report_literals_past_type`). A `\u{…}` that is no
character is DZ0107 in the lexer, and a variant whose implied value its enum's type does not hold is
DZ0502 in `check_enum`, which is said of the first of a run only.

Tests: `tests/errors/literal_past_any_type.dz`, `enum_value_implied_out_of_range.dz`,
`unicode_escape_no_character.dz`; what each type's limits still allow is
`tests/workspace/typed/src/literal_limits.dz`.
