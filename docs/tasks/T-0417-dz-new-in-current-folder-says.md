---
id: T-0417
title: dz new in the current folder says to cd .
milestone: M20
status: done
kind: bug
area: tooling
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 17 of its report.

**What it is.** `dz new --agent .` makes the project in the current folder, then says to run
`cd .` before `dz run`.

**What it would take.** Compiler work only: leave out the `cd` line when the project is the
current folder. A test in `crates/dz/tests`.

## Where the code is

| What | Where |
|---|---|
| The message | `crates/dz/src/main.rs`, "run it, or its test, with" |
| Its test | `new_in_the_current_folder`, `crates/dz/tests/new.rs` |
