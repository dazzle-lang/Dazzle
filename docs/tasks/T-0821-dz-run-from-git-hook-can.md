---
id: T-0821
title: `dz` run from a git hook can check a dependency out over the user's own work
milestone: M16
status: open
kind: bug
area: packaging
---

From the audit of 2026-12-22, [AUD-58](../audit-2026-12-22.md#aud-58): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_project/src/fetch.rs`, about line 225
- `crates/dz_driver/tests/git_sources.rs`
