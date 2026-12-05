---
id: T-0339
title: A module's code compiled a file per Dazzle source file, so an edit recompiles one file
milestone: none
status: open
kind: feature
area: tooling
---

Split out of [T-0338](T-0338-c-backend-measured-against-c.md) on 2026-12-02 so that the C
prototype's numbers measure the language alone. Rewritten for the C output on 2026-12-05,
after the C++ output was deleted (T-0342).

**What it is.** The C build writes one `.c` file per module and one `.inst.c` for its
generic instances, and compiles each to one object (`build/c/obj/`). An edit to one function
recompiles the whole of its module's `.c`. With a `.c` per Dazzle source file, it would
recompile only the edited file's part.

**Why.** In `tests/bench_programs/roguelike_frames` (checked 2026-12-05), the game module
`rogue` is ~4,300 lines of Dazzle across 21 source files and becomes `rogue.c`, about 1.0 MB
of C (1,174 `static` functions), plus `rogue.inst.c`, about 0.4 MB. Editing one function in
`rng.dz` recompiles all of `rogue.c`. A one-function edit's build took ~1.7 s with a debug
`dz` through the system's clang; D-0145's measurements, with a release `dz`, put the same
edit at 511 ms through clang and 263 ms through TCC. How
much a split saves is estimated, not measured: roughly the module's C divided by its file
count, plus what each file then has to repeat.

**What to work out first:**

- **What a file's C needs from its siblings.** A module's `.c` is self-contained: it
  includes only `dz_rt.h` and writes every type definition and prototype it uses itself
  (`pieces::assemble` puts it together from named pieces, T-0349), and most of its
  functions are `static`. Split up, each file's C repeats the type
  definitions it uses, and every function called across files becomes extern with a
  prototype. A body edit must leave the other files' text unchanged, or they recompile too.
- **What the incremental build redoes.** Lowering already works per piece and keeps what an
  edit cannot affect (`crates/dz/src/reuse.rs`, T-0349), and a file whose text is unchanged
  keeps its object (the `.key` beside each object). So an edit that changes only one source
  file's pieces would recompile one file's C without new bookkeeping, if the pieces are
  grouped by source file instead of by module.
- **The instances file** stays one per module; an edit that changes no instance should not
  recompile it.
- **Many small files from clean.** More translation units, each repeating type definitions.
  A clean build may want to combine them, as the C++ build combined a module's pair (T-0199).

**Done means** `roguelike_frames`' one-function edit, and a clean build, measured before and
after on the same day, with a release `dz` through clang and through TCC; the edit, run, and
scale corpora pass; and the log entry written. Compiler work only, for `docs/log/`.

**Where the code is**

| Piece | Where |
|---|---|
| Lowering into named pieces, and a file put together from them | `crates/dz_c/src/lib.rs` (`emit`), `crates/dz_c/src/pieces.rs` (`assemble`) |
| Which modules are lowered, the store of kept pieces | `crates/dz/src/reuse.rs` (`select`, `Records::store`) |
| The C build: a file's object kept by its key, the compile, the link | `crates/dz/src/cbuild.rs` |
| The C++ build's history of module files | `docs/log/tooling.md`, T-0191, T-0195, T-0199 |
