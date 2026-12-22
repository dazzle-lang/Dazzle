---
id: T-0809
title: An early exit in the middle of an expression loses values already moved in
milestone: M5
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-26](../audit-2026-12-22.md#aud-26): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0873 (TEST-02), T-0785 (AUD-02).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lower.rs`, about line 4756

**Done** (2026-12-22): Every value of a list that is on its way to a new owner is held for the exit: one made there, moved out of its place, copied by `.clone()`, chosen by an `if`, a `switch` or a block, or an element of a spread (`hands_over`). It was only one that a call or a literal made. The entry that leaves is now found at any depth, `f(a, g(b, c or return))`, where it had to be an argument of the list itself (`may_leave`); an `or` whose fallback is a plain value no longer counts as leaving.

The drop ledger, `tools/drop_ledger.dz`, says 168 right and 0 wrong. `tests/run/exits_inside_an_expression` has 11 more shapes, of which 10 lost a value before. The C of one other program of `tests/run` changed; all are clean under AddressSanitizer and UBSan.
