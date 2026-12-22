---
id: T-0810
title: `or return` inside a `parallel for` pass is accepted and skips other passes
milestone: M19
status: open
kind: bug
area: concurrency
---

From the audit of 2026-12-22, [AUD-27](../audit-2026-12-22.md#aud-27): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/check/parallel_for.rs`, about line 444
- `tests/errors/parallel_for_or_return.dz`
