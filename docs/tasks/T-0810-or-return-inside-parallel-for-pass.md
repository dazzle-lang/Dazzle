---
id: T-0810
title: `or return` inside a `parallel for` pass is accepted and skips other passes
milestone: M19
status: done
kind: bug
area: concurrency
---

From the audit of 2026-12-22, [AUD-27](../audit-2026-12-22.md#aud-27): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/check/parallel_for.rs`, about line 444
- `tests/errors/parallel_for_or_return.dz`

**Done** (2026-12-22, r330): A bare `or return`, and one with a value, asks `leaves_pass` as a `return` statement does, and is DZ0431. The cause was in `check/or_clause.rs`, which types a bare `return` after `or` itself and never came to the check in `exprs.rs`; `parallel_for.rs` was right. `tests/errors/parallel_for_or_return.dz` has it in functions that return nothing, a `T?`, a `!-> T` and a plain value, and nested in a loop and in an argument, with `or continue` still allowed.
