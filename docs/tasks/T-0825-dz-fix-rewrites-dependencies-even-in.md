---
id: T-0825
title: `dz fix` rewrites dependencies, even in the shared cache
milestone: M16
status: done
kind: bug
area: tooling
---

From the audit of 2026-12-22, [AUD-62](../audit-2026-12-22.md#aud-62): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**Done by T-0782, 2026-12-22**: `dz fix` leaves a fetched library's files as they are, and counts what it did not fix there as left (`crates/dz/tests/fix.rs`, `a_fetched_library_is_left_as_it_is`). There is no shared checkout any more. A `path` dependency is still fixed, as `dz rename` renames in one: it is a folder of the user's own.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/main.rs`, about line 593
- `crates/dz/tests/fix.rs`
