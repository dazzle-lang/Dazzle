---
id: T-1004
title: (T) is T: parentheses around one type group it everywhere
milestone: none
status: done
kind: bug
area: parser
filed: 2026-12-24
---

GAME-24 of `docs/audit-game-2026-12-24.md`. §5.4 says that parentheses around one type group it. The parser made
a tuple of one of them, and the checker took it apart again only before a `?`. So `[3](usize?)` was an array of
tuples, and four errors spoke of `none` and `or`.

## Where the code is

| What | Where |
|---|---|
| reading a type | `crates/dz_parse/src/ty.rs` |
| a type in parentheses | `crates/dz_ast/src/lib.rs`, `TypeKind::Group`, `Type::ungrouped` |
| its meaning | `crates/dz_check/src/lib.rs`, where a type is lowered |
| the formatter, which keeps the ones that matter | `crates/dz_fmt/src/lib.rs` |

**Done** (2026-12-24). A tuple of one type is `(T,)`, and errors write it so. `(..T)`, a pack, is a tuple as it
was. Tests: `tests/run/type_groups`, and a case in `typed/` and one in `typeerrors/`.

**This changes what `(T)` meant** where it was a tuple of one. Nothing in `std`, the tests or the examples wrote
it that way.
