---
id: T-0287
title: dz fmt with no file formats the project, as dz check checks it
milestone: M20
status: open
kind: feature
area: llm-tooling
---

`dz fmt` with no argument prints the usage, where `dz check`, `run` and `test` take the
project in the current folder. An agent making a game from the guide tried it (2026-11-28).
Whether it should format every file the manifest names is the user's call.

## Where the code is

| Piece | Location |
|---|---|
| The command | `cmd_fmt` in `crates/dz/src/main.rs` |
