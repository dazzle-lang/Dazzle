---
id: T-1103
title: `#[test, main_thread]` was not explained
milestone: none
status: done
kind: bug
area: parser
filed: 2026-12-24
---

GAME-43 of `docs/audit-game-2026-12-24.md`. It was "expected `]` to close the attribute, found `,`". It says now
that each attribute has brackets of its own, with a certain fix, and every one of them is read, so a function is
not then told that it lacks one.

Tests: `tests/errors/attributes_in_one_bracket.dz`, `attributes_in_one_bracket_are_given_their_own`.

## Where the code is

| What | Where |
|---|---|
| Attributes read | `parse_attrs` in `crates/dz_parse/src/item.rs` |
| The tests | `crates/dz/tests/fix.rs`, the error corpus |
