---
id: T-1169
title: "`--cc tcc` does not take the shipped TCC, `dz hir | head` panics, `dz expand` prints names that do not parse, and three messages"
milestone: M9
status: done
kind: bug
area: tools
filed: 2026-12-24
---

From the tools audit (WT-32, WT-35 to WT-38, WT-40):

- `dz hir json | head -1` panicked, since `println!` does when its reader has stopped;
- `--cc tcc` with none installed said "cannot run `tcc`" once for each file, and did not take the one shipped with `dz`;
- `dz expand` of a folder said that it was in no project, and warned with `//?/C:/…` paths;
- `dz expand` printed a struct declared in a function as `struct World::best_eleven::Pick`;
- `dz run` where there is no project had no help, and `dz query outline` with no file asked for "one thing".

## Where the code is

| What | Where |
|---|---|
| what every command prints through | `crates/dz/src/out.rs`: this crate's `print!`, `println!`, `eprint!`, `eprintln!` |
| the compiler named | `resolve` in `crates/dz/src/toolchain.rs`; the message in `build`, `crates/dz/src/cbuild.rs` |
| `dz expand` | `cmd_expand` in `crates/dz/src/main.rs`, `Analysis::expanded` in `crates/dz_driver/src/lib.rs` |
| no project | `crates/dz_project/src/load.rs`, `DZ0001` |
| what a question wants | `crates/dz/src/query.rs` |

**Done** (2026-12-25). Every command prints through four macros of its own, which drop what nobody reads; a full disk is still an error. `tcc` is
the shipped one where the user has none on the `PATH`. A compiler that cannot be run is said once, with what named it. `dz expand` prints
each declaration where it was written, so what it prints parses, and `dz expand <folder>` says that it wants a file.

Tests: `a_reader_that_stops_is_no_error`, `expand_prints_a_file_that_parses` and `a_command_with_nothing_to_work_on_says_what_it_wants` in
`crates/dz/tests/command.rs`.
