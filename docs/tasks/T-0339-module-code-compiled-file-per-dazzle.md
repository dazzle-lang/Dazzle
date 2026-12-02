---
id: T-0339
title: A module's code compiled a file per Dazzle source file, so an edit recompiles one file
milestone: none
status: open
kind: feature
area: tooling
---

Split out of [T-0338](T-0338-c-backend-measured-against-c.md) on 2026-12-02 so that the C
prototype's numbers measure the language alone. This change shrinks what an edit recompiles
whatever the output language, so it belongs to both backends and is measured on its own.

**Why.** Today a module's code is one generated file plus its instances file (T-0191; a clean
build compiles the two together, T-0199). In `roguelike_frames` (2026-12-01/02, debug build),
editing one function in the game module recompiles `rogue.cpp`, 2.4 MB for ~4,200 lines of
Dazzle across 21 source files: 0.75 s of clang in an edit that takes 1.09 s. With a file per
Dazzle source file, the edit recompiles only the edited file's part. That is roughly the
module's code divided by its file count, plus the module header each file parses (already
precompiled, T-0195). Estimated, not measured.

**What to work out first:**

- **What a file's code needs from its siblings.** Today functions local to a file can be
  `static` in the module's one file (`file_local_fns`). Split up, every cross-file call needs
  a prototype in the module header, and the header must not change when only a body does,
  or every file recompiles anyway.
- **What the incremental build redoes.** Decisions are made per module (the fingerprints in
  `docs/log/tooling.md`, T-0199's section onward). An edit has to mark only its own file's
  object stale, not the whole module, unless something the other files read has changed:
  a signature, a type, a placement decision another body reads, or the set of called
  instance methods.
- **The instances file** stays one per module; an edit that changes no instance should not
  recompile it.
- **Many small files from clean.** More translation units each parse the header. T-0199
  measured this cost at 100 modules, so a clean build may need to combine files as T-0199
  combines a module's pair.

**Done means** `roguelike_frames`' one-function edit, and a clean build, measured before and
after on the same day; the edit, run, and scale corpora pass; and the log entry written.

**Where the code is**

| Piece | Where |
|---|---|
| What a module emits, and file-local functions | `crates/dz_cpp/src/lib.rs` (`emit_selected`, `module`, `file_local_fns`) |
| The incremental build, combining, the compile | `crates/dz/src/build.rs` |
| Why a module is two files and how they are combined | `docs/log/tooling.md`, T-0191, T-0195, T-0199 |
