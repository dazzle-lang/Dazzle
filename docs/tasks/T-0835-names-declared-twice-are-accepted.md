---
id: T-0835
title: Names declared twice are accepted
milestone: M3
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-36](../audit-2026-12-22.md#aud-36): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/lib.rs`

Done 2026-12-23 (r339). Two variants of an enum or a union, two constants of a type, and a constant,
function or variant with the name of another of them are DZ0302, since each is reached as `T::name`; a
payload's field twice is DZ0519, as a struct's is. `collect_item` and `collect_struct_member` in
`crates/dz_check/src/lib.rs` ask, through `variants_named_once` and `member_named_twice`.

Tests: `tests/errors/variant_declared_twice.dz`, `member_declared_twice.dz`. Every program in `tests/run`
and `examples` still checks.
