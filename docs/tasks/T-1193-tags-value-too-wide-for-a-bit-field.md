---
id: T-1193
title: `tags` took a value no bit-field tag can hold
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

The audit of 2026-12-24 (CT-16). `"Bf.kind" = { b = 9 }` for `unsigned kind : 3` was accepted, its member then never there, though
256 for a `uint8_t` was refused: a value was held to the tag's type, not to its bits.

## Where the code is

| What | Where |
|---|---|
| the entries of `tags` held to the header | `crates/dz_project/src/lib.rs`, where a tag's `CInt` is found |

**Done** (2026-12-25). Its bits are what a value must fit, by the sign of its type.

Tests: `tests/run/interop.rs`, `a_recipes_tags_are_checked_against_the_header`.
