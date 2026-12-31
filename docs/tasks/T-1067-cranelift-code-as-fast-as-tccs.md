---
id: T-1067
title: Cranelift backend: small functions inlined, and thread statics by a register
milestone: none
status: done
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

What was left of the speed of its debug builds. Measured on Windows on one fast core, best of four or
five runs, where the same compiler against itself is 1.00.

## Built

1. **The head of a thread's trace frames is reached without a call**, in a program on Windows: 4
   instructions that Cranelift has for it, and the two relocations written as TCC's linker reads them.
   A call was 8 to 15% of what ordinary programs did. Not in what `dz dev` swaps, whose runtime is another
   library's, nor yet on Linux and macOS.
2. **A trace frame is linked only where something can read it** (`frames.rs`). Only a panic prints the
   trace, and only what a function calls can panic: one that calls nothing links none, and one that
   calls only where it fails, as `List`'s index does, links it there. `dz dev`'s programs gain most, a
   frame there being a call into another library.
3. **A constant that is a number is that number.** `dz_c` makes a function of each `const` and each field's
   default, which a C compiler inlines and Cranelift called: in a loop, each time round.

| Program | 1 | 2 | 3 |
|---|---|---|---|
| `astar` | 0.91 | 0.87 | |
| `json` | 0.91 | 0.89 | 1.00 |
| `game_frames` | 0.82 | 0.68 | 0.92 |
| `nbody` | 1.00 | 1.00 | 0.79 |
| `ecs` | | 0.83 | 0.99 |
| `raytrace` | | 0.86 | 1.00 |
| `words` | | 0.82 | 0.99 |
| `generics` | | 0.85 | |

Each is that step alone, against the one before it.

## Not built: inlining

Tried on `std`'s functions of up to 40 instructions, before step 2: 5 to 18% faster, 11% over seven programs,
less than step 2 gives for nothing. It would cost what a debug build is for: an edit to a small function
would make every function it is in again, where a reload now makes one, and a breakpoint in it would not
stop. The runtime header's own functions were 5% of the time in ten programs.

Cranelift 0.125's inliner also takes the wrong global where a function it inlines names one: it copies the callee's
`symbol` values without giving their names the caller's numbers. Whoever tries again declares the names in the
caller first.

## Where the code is

| What | Where |
|---|---|
| The thread's top frame | `crates/dz_clif/src/emit.rs`, `reach_threads`; `lower.rs`, where `trace` is asked for |
| Which functions link a frame | `crates/dz_clif/src/frames.rs` |
| Which functions are numbers | `crates/dz_clif/src/plain.rs`, `number`; `emit.rs`, `number`; the key, `kept.rs` |
| The test of every trace against C's | `crates/dz/tests/cranelift.rs`, `failing.dz` |
