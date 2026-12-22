---
id: T-0800
title: A `#[thread_local]` static lent to parallel code races with its own thread
milestone: M19
status: open
kind: bug
area: concurrency
---

From the audit of 2026-12-22, [AUD-17](../audit-2026-12-22.md#aud-17): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**Needs the user's decision first**: D-0187.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/threads.rs`, about line 506
- `tools/fuzz_parallel.py`
