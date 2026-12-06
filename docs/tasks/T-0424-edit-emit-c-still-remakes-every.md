---
id: T-0424
title: An edit's emit C still remakes every file: 165 ms at 100 modules where the module's lowering is 7 ms
milestone: none
status: open
kind: bug
area: codegen
---

What T-0403 left. After a one-line edit to a leaf module of the 100-module scale project
(`python3 tools/bench_scale.py generate 100 <dir>`, edit `m099`), `dz build --debug
--timings` spends 165 ms in `emit C` (median of three, 2026-12-06, commit 288ba746), where
lowering the changed module is 7 ms of it. Every build puts together all ~200 files and
25 MB of C again, though only the edited module's files differ.

Where the rest goes, measured with temporary timers before the files were put together on
threads (`emit C` was 209 ms then):

| Step | ms |
|---|---:|
| reading the pieces store (`Records::store`, `Pieces::from_text`, 22 MB) | 31 |
| `Pieces::kept`: what the store holds of the modules not lowered | 37 |
| `pieces::assemble`, shared: declarations, copies, instance links, which file owns each instance | 35 |
| `pieces::assemble`, each file (now on up to 8 threads) | 70 |
| `with_embedded_lines`, every file | ~13 |
| comparing each file with the one on disk, writing what differs | ~5 |

Ways in, roughly by what they would save:

- **Reuse a file whose inputs did not change.** A file is a pure function of the pieces it
  reads: its functions, the copies and instances they reach, the declarations, types,
  locations and literals they name (T-0348). Record each file's inputs (or their hash) with
  the store; on an edit, the pieces that differ from the store's are the lowered modules'
  only, so a file none of whose inputs changed is the file on disk, and neither assembled nor
  rewritten nor given its `#line`s again. The verify mode (`DZ_INCREMENTAL=verify` in
  `cbuild::write`), the cleanup of stale files and `obj` reuse all read `out.files` as every
  file, so they must learn which were kept. Which file owns an instance is decided across all
  modules in order, so that assignment must be recorded too or recomputed cheaply.
- **A store that is cheaper to read**: one allocation per field today, into `BTreeMap`s.
- **`kept` without rebuilding maps**: `Pieces::only` rebuilds every map by filtering; the
  names it keeps are copied into owned `String`s first.

Not worth it, measured: running `with_embedded_lines` on threads in `cbuild` made an edit
20 ms slower (glibc's allocator, freeing across threads, is the likely cause).

Done when an edit's `emit C` at 100 modules is within a few times the changed module's
lowering, with the C the same byte for byte as a whole build's (`DZ_INCREMENTAL=verify`).

## Where the code is

| What | Where |
|---|---|
| The emit step, its reuse loop, `#line`s, and the files it writes | `crates/dz/src/cbuild.rs`, `write` |
| `#line` renames | `crates/dz/src/build.rs`, `with_embedded_lines` |
| The pieces store and what an edit keeps of it | `crates/dz/src/reuse.rs` (`Records::store`); `crates/dz_c/src/pieces.rs` (`Pieces::from_text`, `kept`, `reach`, `only`) |
| Putting the files together | `crates/dz_c/src/pieces.rs`, `assemble` and `in_parallel` |
| Each file's type definitions | `crates/dz_c/src/types.rs`, `TypeDeps`, `section` |
| How to measure | T-0403's file: callgrind with `--toggle-collect`, `perf` being unavailable here |
