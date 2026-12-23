---
id: T-0863
title: A project whose path holds `[`, `]`, `?` or `*` does not load
milestone: M2
status: done
kind: bug
area: project
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-86](../audit-2026-12-22.md#aud-86): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_project/src/lib.rs`, about line 2614

Done 2026-12-23. `dz_project::pattern_in` joins a manifest's pattern to the project's folder with the folder's own
name escaped, for `sources`, `exclude`, a library's `sources` and the build stamp. `glob_entries` takes a pattern with
nothing left to match as the path it is, as before. Test: `a_folder_with_brackets_in_its_name_builds` in
`crates/dz/tests/stamp.rs`, with a C library and a sibling folder the name would match.
