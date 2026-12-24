---
id: T-1129
title: `dz run lone.dz` and `dz check lone.dz`
milestone: M22
status: done
kind: feature
area: tooling
filed: 2026-12-24
---

From [GAME-17](../audit-game-2026-12-24.md#game-17), answered by the owner on 2026-12-24.

Decided in D-0234: **`dz run lone.dz` and `dz check lone.dz` take a file that is in no project**: it is a project of that one file with `std` open, and its build goes in the user's cache folder, never beside the file. Other commands take a project's folder, as before.

## Where the code is

| What | Where |
|---|---|
| The project that stands for a file, and its name | `crates/dz/src/lone.rs` |
| Whether a project lists a file, and the file as an entry of `sources` | `crates/dz_project/src/lone.rs` |
| Where the two commands take it | `one_file` in `crates/dz/src/main.rs` |
| The refusal of a file elsewhere (T-1005) | `source_for_a_project` in `crates/dz_project/src/lib.rs` |

**Done** (2026-12-24): the file is given a folder in the cache, `files/<name>-<hash of its path>/`, holding a
`dazzle.toml` whose one source is the file where it is, and the build. Everything after that sees a project, so
`--release`, `--cc`, `-- args`, `--format=json`, reuse of the last build and the exit code are a project's, and a
diagnostic names the file itself. The 32 last used are kept, as the cache's other folders are.

What the decision left open:

- **"In no project" means that no manifest lists it**, in its folder or above, since a folder is not a project (§3).
  A scratch file beside a project's `src` runs; one its `sources` name is refused with the project's folder, as is any
  file under a `dazzle.toml` whose `sources` cannot be read.
- **What the program is given goes after `--`**, as for a project.
- What is refused leaves nothing behind either: `dz build lone.dz` and `dz run gone.dz` made a `build` folder for
  their lock before they said so (`lock` in `crates/dz/src/cbuild.rs`).
- The file's name makes the module's, so `my-tool.dz` is `my_tool`, `2048.dz` is `_2048` and `std.dz` is `std_`.

Tests: `one_file_runs_and_leaves_nothing_beside_it` and `a_source_file_of_a_project_is_refused` in
`crates/dz/tests/command.rs`, and those of the two `lone.rs`.
