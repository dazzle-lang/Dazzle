---
id: T-1555
title: A link that could not write the program said a definition was missing
milestone: M12
status: done
kind: bug
area: cli
filed: 2026-12-29
---

On Windows a virus scanner opens a program as soon as it is written, and a build right after another found it open: clang's link ended with LNK1104 on the program itself, and `dz` said that "the linker could not find something the program
calls", with help about a library's recipe. The program is moved out of the way before the link where it is held then (T-1284), but not where it is opened a moment later. An optimised build with clang or gcc could also take it for a linker
that cannot do link-time optimisation, and remember that.

A link that fails so is run again for up to two seconds. Where it still does, the error says that another program has it open, and to close it. The words it is known by are those that MSVC's linker, GNU ld,
lld and TCC each gave of a program held on purpose.

## Where the code is

| What | Where |
|---|---|
| The words, and the link run again | `program_held`, `says_held` and `run_linker`, `crates/dz/src/build.rs` |
| What is said | `link_failed`, `crates/dz/src/cbuild.rs` |
| The test | `a_program_held_open_is_told_apart`, `crates/dz/src/build.rs` |
