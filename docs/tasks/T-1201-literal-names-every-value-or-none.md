---
id: T-1201
title: A bare value among named ones in a literal is dropped in silence
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-24
---

Found by the audit of what other languages' users write, 2026-12-24 (WT-20). `Hero{ hp, name: String("b") }`
compiled, left `hp` at its default, and never ran a call written there.

**Done** (2026-12-24). A value with no name among named ones is `DZ0558`, as it is among a call's arguments, once
for each literal, and nothing is then said to be missing. Where the bare value is a field's name the help
says `hp: hp` and `dz fix` writes it. JavaScript's and Rust's shorthand is not built: the owner did not
ask for it. The same function reads a struct's literal, `.{ … }`, a variant's and a derived struct's, and a
macro's expansion is read as any other. An enum set's `.{ .A, x: .B }` was `DZ0501` already, and there is no
struct update.

## Where the code is

| What | Where |
|---|---|
| a literal's values matched with fields | `crates/dz_check/src/check/aggregates.rs`, `field_values` |
| the refusal | the same file, `refuse_unnamed_value` |

Tests: `tests/errors/literal_value_unnamed`; `tests/run/literal_named_or_not`; `crates/dz/tests/fix.rs`,
`a_value_with_its_fields_name_is_named`.
