---
id: T-0812
title: A number given to an optional does not take its type
milestone: M8
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-29](../audit-2026-12-22.md#aud-29): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/check/literals.rs`, about line 267

**Done** (2026-12-22, r331): An expression of number literals alone, wanted as a `T?` where `T` is a number, is typed as wanted as a `T` (`expr` in `check/exprs.rs`): its range is checked, and `i64?`, `u64?` and `f32?` get the literal's own value. `tests/errors/optional_number_range.dz` has eight that were cut to fit, and `tests/run/optional_numbers` the ones that could not be written or were rounded.
