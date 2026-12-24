---
id: T-1005
title: dz run of a source file reads it as a manifest
milestone: none
status: done
kind: bug
area: cli
filed: 2026-12-24
---

GAME-17 of `docs/audit-game-2026-12-24.md`. `dz run lone.dz` gave an error for each line of the program, about a
`[module]` table.

## Where the code is

| What | Where |
|---|---|
| the check | `crates/dz_project/src/lib.rs`, `load_for` and `source_for_a_project` |

**Done** (2026-12-24): one `DZ0001`, for every command that takes a project. It names the folder of the project
the file is in, or `dz new` where it is in none. Test: `a_source_file_is_not_a_project` in
`crates/dz/tests/command.rs`.

**Not covered**: whether `dz run` should run the file, a question for the user, in GAME-17.
