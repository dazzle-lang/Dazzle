---
id: T-0827
title: `dz fix` changes what a program computes
milestone: M3
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-75](../audit-2026-12-22.md#aud-75): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/check/trait_calls.rs`, about line 106
- `crates/dz/tests/fix.rs`

**Done** (2026-12-22): only the word goes, and the brackets stay, unless what they hold is a name, a field, an element or a call and nothing else, no comment either (`move_removed`, `crates/dz_check/src/check/trait_calls.rs`). `crates/dz/tests/fix.rs`.
