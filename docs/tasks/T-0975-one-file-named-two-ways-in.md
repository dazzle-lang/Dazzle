---
id: T-0975
title: One file named two ways in `sources` is loaded twice
milestone: M22
status: done
kind: bug
area: project
filed: 2026-12-23
---

From the audit of 2026-12-23, B18: **low**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). A file `sources` names twice, `src/a.dz` and `src/../src/a.dz`, or `SRC/A.DZ`
where the system does not tell them apart, or through a symbolic link to its folder, is one file. It
was compared by its text, so its declarations were each reported as declared twice. A recipe's
`sources` are compared the same way, where one file compiled twice did not link.

## Where the code is

| What | Where |
|---|---|
| the files a list has named | `crates/dz_project/src/lib.rs`, `NamedFiles`, used by `expand_sources` and `lib_sources` |
| tests | `crates/dz_project/tests/manifest_keys.rs`, `one_file_named_two_ways_is_loaded_once` |
