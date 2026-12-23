---
id: T-0854
title: Gaps in `dazzle.lock`
milestone: M16
status: done
kind: bug
area: packaging
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-70](../audit-2026-12-22.md#aud-70): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_project/src/fetch.rs`, about line 94
- `crates/dz/src/fresh.rs`, about line 267

Done 2026-12-23. An entry of `dazzle.lock` that cannot be read, a commit that is not one, and a `rev`'s
entry that names another commit are each an error (`DZ0004`) at the entry, and the file stays as it is. The
file is written through a temporary one, the build that writes it reads it into its stamp, so deleting it
or an entry builds again, and `dz` says that it wrote it. Failing where it would write, for CI, is a
`--locked` option, a feature nobody has asked for yet. `crates/dz_driver/tests/git_sources.rs`.
