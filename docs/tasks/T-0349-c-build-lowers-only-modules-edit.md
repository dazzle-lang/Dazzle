---
id: T-0349
title: The C build lowers only the modules an edit can affect
milestone: none
status: done
kind: feature
area: codegen
---

**What it is.** The second of T-0348's three steps toward the C++ build's reuse. The C++
build re-runs ownership, instantiation and emission only for the modules an edit can affect
(`reuse.rs`, T-0197); the C build did all three for the whole program every build. On the
100-module project (`tools/bench_scale.py`) a one-line edit's debug build took 3.0 s:
ownership 0.46 s, instantiation 0.26 s and emitting C 1.4 s, of which lowering was 0.89 s
(measured 2026-12-03).

**What was built** (2026-12-03):

- **Lowering makes named pieces** (`dz_c::Pieces`): functions (a module's own, instances,
  copies), helpers made per type, trait tables, natives, types, string literals and
  locations. The files are put together from pieces alone (`pieces::assemble`).
- **One store of every piece** beside the records (`reuse::Records::store`). A build lowers
  the modules `reuse.rs`'s selection chooses and takes the rest from the store
  (`Pieces::kept`): what the kept modules' own functions reach, without a lowered module's
  own functions.
- **Facts**: what a module's callers' C reads of it beyond its signatures (its functions'
  out form, whether one takes a result placement, the text of those copied into callers),
  hashed into its record. When a lowered module's facts change, the kept modules above it
  are instantiated again and lowered too.
- A program that reads the type table is lowered whole.
- `DZ_INCREMENTAL=verify` lowers the whole program too and fails on any file that differs;
  `crates/dz/tests/incremental.rs` runs every scenario through C as well as C++.

**Result**: the same edit takes 1.53 s. Ownership is 20 ms, instantiation 11 ms, and emitting
C 0.36 s, of which lowering is 11 ms, taking the kept pieces 65 ms and putting the files
together 0.25 s. Verify held on leaf, middle and root edits, and through files and modules
added, deleted and renamed. Every function body is what T-0348 wrote, so the benchmarks run
the same code.

**What is left**: placement (0.24 s) and type checking (0.19 s) still run on the whole
program, and every file is put together again, though a kept module's own `.c` cannot change.
T-0350 shares `std`'s objects across projects.

## Where the code is

| What | Where |
|---|---|
| Lowering, which modules, the pieces taken out of `Gen` | `crates/dz_c/src/lib.rs` (`emit`, `Gen::request`, `request_modules`, `split_helpers`, `idents`) |
| The pieces, the store's text, the kept closure, putting files together | `crates/dz_c/src/pieces.rs` (`Pieces::kept`, `reach`, `to_text`, `assemble`) |
| Out form, copied bodies | `crates/dz_c/src/lower.rs` (`out_kind`), `crates/dz_c/src/lib.rs` (`copied_body`, `Gen::function`) |
| Types, each type's names found once | `crates/dz_c/src/types.rs` (`section`, `TypeDeps`) |
| Records, the store, facts, which modules | `crates/dz/src/reuse.rs` (`load_c`, `write_c`, `store`, `facts_changed`, `select`) |
| The loop: lower, check facts, verify | `crates/dz/src/cbuild.rs` (`cmd`, `build`, `Reusing`) |
| The edit corpus | `crates/dz/tests/incremental.rs` |
