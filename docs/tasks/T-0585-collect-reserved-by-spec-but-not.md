---
id: T-0585
title: `collect` is reserved by the spec but not by the compiler
milestone: none
status: done
kind: bug
area: language
---

Spec §2.7 and §9.9 list `collect` as reserved. `let collect = 1` compiles. Either reserve it,
or take it out of the spec if the plan for it changed.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

Reserved, with more beside it (the user's call, D-0166, r260): `collect`, `try`, `final`,
`match`, `catch` and `throw` join `async`, `await`, `where`, `yield` and `comptime` in
`dz_lex::RESERVED`, so naming anything with one is `DZ0206`. `match`'s help says Dazzle's is
`switch`, and `throw`, `catch` and `try`'s that Dazzle has no exceptions; the statement hints
for `match x {` and `try { … } catch` (T-0059) are unchanged. The `typed` workspace's
`Mailbox::collect` is `fetch` now. `tests/errors/reserved_words_as_names.dz` holds one error
for each.

| Where | |
|---|---|
| `crates/dz_lex/src/token.rs`, `RESERVED` | the list |
| `crates/dz_parse/src/lib.rs`, `parse_ident` | `DZ0206` and its help |
| `docs/spec/02-lexical-structure.md`, §2.7 | the reserved words |
