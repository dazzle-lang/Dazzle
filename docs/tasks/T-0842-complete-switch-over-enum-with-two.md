---
id: T-0842
title: A complete `switch` over an enum with two names for one value cannot be written
milestone: M8
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-49](../audit-2026-12-22.md#aud-49): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Done 2026-12-23 (r342). `TypeTable::enum_value` gives a variant's value, written or implied, to the checker
and the C alike. An arm covers every variant with the value of one it names (`cover_aliases`,
`check/patterns.rs`), so naming either is exhaustive, a later arm for another name is DZ0548 and says which
name matched, and one arm may name several, which C is given as one label.

Tests: `tests/run/switching`, `tests/run/cinterop` with an enum of `mini.h`,
`tests/errors/switch_two_names_of_one_value.dz`.
