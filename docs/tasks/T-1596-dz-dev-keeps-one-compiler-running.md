---
id: T-1596
title: dz dev keeps one compiler running between reloads
milestone: none
status: open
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

## Where the code is

| What | Where |
|---|---|
| A reload, and the process it starts to build | `reload`, `build`, `build_code` in `crates/dz/src/dev.rs` |
| What the editor keeps between analyses | `parsed_kept`, `resolve`, `check`, `ownership_kept`, `instantiation_kept` in `crates/dz_driver/src/lib.rs` |
| Where a process says it analyses once | `analyse_once`, there |
| The three files a reload links | `crates/dz/src/hot.rs` |
