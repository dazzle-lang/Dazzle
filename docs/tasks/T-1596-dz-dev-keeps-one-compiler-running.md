---
id: T-1596
title: dz dev keeps one compiler running between reloads
milestone: none
status: done
kind: feature
area: tooling
filed: 2026-12-31
---

The user's call, 2026-12-31: how fast a reload is matters more than how fast a build is, and the compiler
behind it should live as long as `dz dev` does, as a website's watcher does.

`dz dev` stays, but starts a new `dz` for each reload (`Session::build` in `crates/dz/src/dev.rs`). It reads,
resolves and checks every module again, and what it knew goes with it. On a project of 50 modules an ordinary
debug build after a one-line edit takes about 0.5 s, of which some 180 ms are that. A reload's own time is still to
be measured.

## The way

- **One compiler process beside `dz dev`**, asked over a pipe for each build. Not in `dz dev` itself: a build that
  crashes must end neither it nor the program. One that ends is started again.
- **It keeps what the editor's server keeps** already (T-0023): each unchanged file's tree, each unchanged layer
  resolved and checked, each unchanged body's checking and ownership. `analyse_once` turns that off for a
  build, and `Mode::Editor` turns it on. A build needs it without the editor's leniency.
- **Then** what is kept on disk for the next build, in memory instead: the pieces' store is 15 MB there.

This is the second way of T-0430, "a resident process", whose open questions `dz dev` answers: where it
lives, who asks it, and that only one asks at a time.

What to hold it to: the C of a build it makes is the same as a new process's, after any edit. `tools/fuzz_incremental.py`
does this for builds and could for these.

## What was built

- **`dz dev --builds`**, one process for each `dz dev`: a line on its standard input asks for a build, and what the build
  says comes on its standard error, with a line after it that says whether it did. One that has ended is started
  again for the next build, and so is one whose `dz` has been replaced on disk.
- It keeps each file's tree and each unchanged body's checking, as the editor's server does. The rest it reads from the
  disk, as any build does.
- **What the last build lowered is used again** (T-0193), which a build of `dz dev`'s did not do at all: the runtime is told
  of every function and table of a program whose code can be swapped, and what a module not lowered has of them is
  now noted with its pieces, as text. What cannot be said so has the whole program lowered.
- It answers once the library is there, before it writes what the next build is to find, and looks for no stamp.

A reload, from asked to the new code in, middle of 8, bundled TCC, Windows (`tools/bench_reload.py`):

| Modules, about 500 lines each | Before | After |
|---|---|---|
| 1 | 290 ms | 180 ms |
| 10 | 440 ms | 230 ms |
| 50 | 1,070 ms | 410 ms |

The first reload of 50 modules takes 860 ms, as nothing is kept before the first build. Not measured on Linux or macOS.
The process has about 390 MiB with 10 modules, the same after 100 builds as after 30.

**The pieces' store in memory** was tried as well: 690 ms against 710 at 50 modules, twice, with the machine's cores slowed.
That is 3%, for a second copy of 17 MB that must never differ from the disk's, so it is not in.

## How it is held to a clean build

- `what_dz_dev_builds_again_equals_a_clean_build` (`crates/dz/tests/incremental.rs`): the hand-written edits, each built by one process.
- `tools/fuzz_incremental.py --kept` and `--hot`: 3,000 random edits, none different.

The first found that a process that stays had another key for its second build than for its first: to read a C header sets
`LIBCLANG_PATH`, which the key holds. The second build used nothing of the first.

## Left

- A C compiler replaced while `dz dev` runs is not noticed until it is started again.
- At 50 modules more than half of what is left is the C compiler and the linker. Placement and lowering are most of the rest.

## Where the code is

| What | Where |
|---|---|
| The process, what it is asked and says | `Compiler`, `build_when_asked`, `build_code` in `crates/dz/src/dev.rs` |
| A build that makes another after it | `CArgs::ready`, `Analysed`, `stamps` in `crates/dz/src/cbuild.rs`; `analyse_again` in `crates/dz_driver/src/lib.rs` |
| What is noted of the code a module gives the runtime | `crates/dz_c/src/notes.rs`; `Pieces::hot` in `pieces.rs`; `hot_tail` in `hot.rs` |
| Where a build asks for the notes of what it keeps | `Records::kept_hot` in `crates/dz/src/reuse.rs`, `Lowerer::run` in `cbuild.rs` |
| The key of a build | `key`, `environment` in `crates/dz/src/fresh.rs` |
| What the editor keeps between analyses | `parsed_kept`, `check` in `crates/dz_driver/src/lib.rs` |
