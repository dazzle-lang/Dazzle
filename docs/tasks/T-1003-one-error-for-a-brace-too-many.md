---
id: T-1003
title: One brace too many, or a mut inside a tuple of names, gives one error
milestone: none
status: done
kind: bug
area: parser
filed: 2026-12-24
---

GAME-11 and GAME-23 of `docs/audit-game-2026-12-24.md`. After an error the parser skips to the end of the
statement and counts the brackets it passes. A closing one it had not seen opened made the count negative, and
the skip then ran past the end of the block: "expected `}`, found end of file" for a file with none missing. And
a `}` too many in a method ended the struct, which was said only by an error at the struct's own last `}`.

## Where the code is

| What | Where |
|---|---|
| the skip | `crates/dz_parse/src/lib.rs`, `recover_to_statement_end` |
| a body closed early | `crates/dz_parse/src/lib.rs`, `body_closed_early` |
| who asks | `crates/dz_parse/src/item.rs`, `parse_members` and `parse_file` |
| a tuple of names | `crates/dz_parse/src/stmt.rs` |

**Done** (2026-12-24). The brace gives one `DZ0202`, at the statement left outside, which also points at the `}`
that ended the function. It is given only in a file with more `}` than `{`, so a statement in the wrong place is
still that. `let (a, mut b)` is one `DZ0207`, which says that `mut` goes before the whole tuple. Whether the
names may take `mut` one by one is a question for the user, in GAME-11. Tests:
`tests/errors/{brace_too_many_in_a_method,brace_too_many_in_a_function,mut_in_a_tuple}.dz`.

**Not covered**: a `}` too many after the last statement of a body, where nothing is left outside but the
struct's next member, which reads as a declaration of the file.
