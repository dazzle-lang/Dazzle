---
id: T-1611
title: A reload of a big program keeps what it knew of the last build
milestone: none
status: done
kind: feature
area: codegen
filed: 2026-12-31
---

A follow-up of [T-1596](T-1596-dz-dev-keeps-one-compiler-running.md): where the time of a reload in a program of 50 modules went, and what of it
was the same work as the last time.

Measured with `--timings` on Windows, the bundled TCC as linker, the middle of 5, the two compilers in turn. They count about 24 ms of writing records
that `dz dev` does after the new code is in:

| Modules | Edit | Before | After |
|---|---|---|---|
| 10 | a function's body | 180 ms | 158 ms |
| 10 | and a line added at the top of the file | 176 ms | 158 ms |
| 50 | a function's body | 403 ms | 369 ms |
| 50 | and a line added at the top of the file | 398 ms | 330 ms |

The machine's own noise is some 30 ms at 50 modules. In four other runs that size went from 358 to 387 ms down to 329 to 352.

## What was built

- **The last build's pieces stay in memory** where a compiler stays, `dz dev`'s (`Remembered`). They are good while both files of the store have the
  size and time that this process left them with, so another `dz` that builds there is seen.
- **What is kept is walked once.** It was found once for the lowering, and again for each backend's own use.
- **Which modules reach an instance that moved** is asked back from the instances that did (`Pieces::citing`), not of everything: an added line
  moves a few, and the whole graph of 50 modules was sorted for them.
- **A text, a source location and what a trace calls a function are made without reading C** (`crates/dz_clif/src/plain.rs`). They are the constants a
  program has most of, 15 thousand at 50 modules, and all are in each object. Every program of `tests/run`, 468, has the same code and data by it
  byte for byte as by the compiler before.

That comparison found a mistake: a debugger named a function by one of its closures or by its name in C, `std__own_malloc`, where the line with its name
is not the first of its text. `plain::site_line` looks for its own.

What did not help, so nobody tries it again: positions counted from a function's own line, which saves 1 to 3 ms, and remembering which name in a
table is which.

## What is left of a reload at 50 modules

Type check 24 ms, placement 41 (25 of them generic bodies placed again), lowering 32, Cranelift 66 (24 of them taking over what is kept), the link 23 to
37, the manifests and the files' times 22.

## Where the code is

| What | Where |
|---|---|
| The pieces that stay in memory, and what is kept | `Remembered`, `only_kept` in `crates/dz/src/reuse.rs` |
| Who reaches what moved | `Pieces::citing` in `crates/dz_c/src/pieces.rs` |
| The plain constants | `crates/dz_clif/src/plain.rs`, `define_plain` in `emit.rs` |

Tests: `a_moved_instance_is_cited_by_the_modules_that_reach_it` in `pieces.rs`, those of `plain.rs`, and `crates/dz/tests/incremental.rs`, which holds
each of a series of builds by one process to a clean one.
