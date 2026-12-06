---
id: T-0416
title: dz new --help is an error
milestone: M20
status: done
kind: bug
area: tooling
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 17 of its report.

**What it is.** `dz new --help` prints "error: `dz new` has no `--help`" and the whole help,
and exits 1. Every other command line tool takes `--help`.

**What it would take.** Compiler work only: `--help` and `-h` print `dz new`'s part of the
help and exit 0; check the other subcommands take it too. A test in `crates/dz/tests`.

## Where the code is

| What | Where |
|---|---|
| `dz new`'s flags | `crates/dz/src/main.rs`, "`dz new` has no" |
| `--help` after any command | `command_help` and its call in `dz_main`, `crates/dz/src/main.rs`; `every_command_takes_help` in `crates/dz/tests/new.rs` |
