---
id: T-0805
title: A `switch` used as a value reads uninitialised memory when nothing matches
milestone: M8
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-22](../audit-2026-12-22.md#aud-22): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0786 (AUD-03).

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/check/patterns.rs`, about line 247

**Done** (2026-12-22, r314): `DZ0513` where the value is used and no `default` gives one; both
`bool`s are enough. `tests/errors/switch_value_with_no_default.dz`, `typed`, `typeerrors` and the
feature matrix.
