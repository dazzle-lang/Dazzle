---
id: T-0287
title: dz fmt with no file formats the project, as dz check checks it
milestone: M20
status: done
kind: feature
area: llm-tooling
---

`dz fmt` with no argument prints the usage, where `dz check`, `run` and `test` take the
project in the current folder. An agent making a game from the guide tried it (2026-11-28).
Whether it should format every file the manifest names is the user's call.

**Done 2026-12-02** (the user's call that day: yes, in 0.3). `dz fmt` and `dz fmt --check` with
no file take the project in the current folder: every `.dz` file its manifest's `sources`
names, read offline, its dependencies left alone. With no `dazzle.toml` there, it says so.
`fmt_with_no_file_takes_the_project` in `crates/dz/tests/new.rs` pins it.

## Where the code is

| Piece | Location |
|---|---|
| The command | `cmd_fmt` in `crates/dz/src/main.rs`; the project's files from `dz_project::load_for`, offline |
