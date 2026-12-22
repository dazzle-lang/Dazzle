---
id: T-0793
title: A function value that was never set is null, and calling it crashes
milestone: M3
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-10](../audit-2026-12-22.md#aud-10): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**The rule is settled**: D-0180 (2026-12-22).

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/lib.rs`, about line 1152

**Done** (2026-12-22, r320): by D-0180: `missing_default_within` in `crates/dz_check/src/lib.rs` answers `NoDefault::NeverNull` for a function type and a reference, looks into a union's first variant for one, and `dz_mono` asks it of each instance. A reference in a `List` that was resized was null in the same way. No program of the corpus or the examples relied on it. `tests/errors/function_value_not_given.dz`, `function_value_in_an_instance.dz`, and a row in the feature matrix.
