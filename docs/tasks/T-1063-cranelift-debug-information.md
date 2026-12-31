---
id: T-1063
title: Cranelift backend: debug information
milestone: none
status: done
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

A program it builds has none: a debugger shows no lines. A panic does say its line and its stack
of calls, which come from the program's own trace frames.

## What was built

A debug build says to a debugger what one through C does: the program's lines, each function's parameters
and variables with their types, and its statics. It is DWARF 4, written by hand (`debug.rs`): four small sections, for which
`gimli` would have been one more dependency, and TCC's linker carries it, given `-gdwarf`.

- **Lines** are those of the `#line`s in the C the lowering writes, which the reader now keeps with each statement.
- **A variable in a register is written to the frame too**, each time it is set. So its place is one for the whole
  function, and `Notes` needs nothing of where Cranelift moves values.
- **What a function says is kept with its code** for the next build, and so is each struct's layout, so an edit
  asks for what it reaches and no more.
- An optimised build says nothing, as before.

## What it costs

Measured on Windows, 2026-12-31, against the same `dz` without it.

- **A reload of `dz dev`**: 148 to 155 ms with 10 modules, 345 to 349 with 50 (medians of 24 and 20 edits). It was 18 and 30 ms at
  first: ten of them went to hashing all of `std` for the name of the folder its copies are in, once a build
  (`c_std_sources` in `shared.rs`), which is done once a process now.
- **A program's time**, as its variables are written to the frame: 1.03 to 1.09 of what it was for `json`, `astar`, `expr`, `words`,
  `raytrace`, `generics` and `game_frames`, and 1.63 for `nbody`, whose loop sets ten variables and does little else. Against TCC's
  build, whose variables are all in the frame, it is 0.26 (`raytrace`) to 0.57 (`nbody`).
- **The program's file** is half as large again: 728 to 1,086 KiB with 10 modules.

## Where the code is

| What | Where |
|---|---|
| What is said, and the DWARF | `crates/dz_clif/src/debug.rs` |
| A statement's line | `Names::line` in `token.rs`, `Stmt::At` in `ast.rs`, `Lower::at` in `lower.rs` |
| A variable's place | `Lower::show` and `set_var` in `lower.rs` |
| Kept for the next build | `Code::told` and `Layouts` in `kept.rs` |
| The files' names on disk | `names_on_disk` in `crates/dz/src/cbuild.rs` |
| The tests, with gdb | `crates/dz/tests/gdb_printers.rs` |
