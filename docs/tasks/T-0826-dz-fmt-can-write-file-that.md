---
id: T-0826
title: `dz fmt` can write a file that no longer parses, and deletes comments
milestone: M1
status: open
kind: bug
area: fmt
---

From the audit of 2026-12-22, [AUD-74](../audit-2026-12-22.md#aud-74): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_fmt/src/lib.rs`, about line 1228
