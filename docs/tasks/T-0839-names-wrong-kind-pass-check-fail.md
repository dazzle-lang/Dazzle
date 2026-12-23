---
id: T-0839
title: Names of the wrong kind pass the check and fail in the build
milestone: M3
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-46](../audit-2026-12-22.md#aud-46): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0814 (AUD-31).

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/check/paths.rs`, about line 87
- `crates/dz_check/src/lib.rs`, about line 4156

Done 2026-12-23. Where a type is wanted, `not_a_type` (`crates/dz_check/src/lib.rs`) says what a path that
leads to none is: a value's name, a variant, a member. Where a value is wanted, `not_a_value`
(`check/paths.rs`) does for a type, a trait, a module and a trait's method, and a built-in function given as
a value is DZ0503. A program's own function named as a built-in one is found first. Both ask `untold`
first: a name the resolver refused, or one whose own binding was a mistake, is told already.

The assertion that an accepted program holds no error node is T-0877's.

Tests: `tests/errors/name_of_the_wrong_kind.dz`, `tests/run/builtin_names`.
