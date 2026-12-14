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

## 2026-12-14: the cheap ways in, done

The same edit, temporary timers again, median of five (the store is 35 MB now, 37k pieces).
The steps before were timed under a heavier load than after; the totals are from runs of
master (d3a20a97) and of this change taken in turn, twice each, as `--timings` reports them:

| Step | before ms | after ms |
|---|---:|---:|
| reading the store | 33 | 30 |
| `Pieces::kept` | 54 | 35 |
| `pieces::assemble`, shared | 61 | 52 |
| `pieces::assemble`, each file | 19 | 14 |
| `with_embedded_lines`, every file | 30 | 3 |
| comparing and writing | 7 | 0.6 |
| **`emit C`** (`--timings`) | **200, 198** | **149, 149** |

What did it:

- **A file already on disk is not renamed, compared or written again.** `cbuild::write`
  keeps, in `build/c/obj/dz/files`, each `.c` file's key (SipHash of its text before its
  `#line`s are renamed, and of the renames) and the size and time it had on disk once
  written. A file whose key and stamp are the last build's is left alone. Of an edit's 206
  files, the edited module's two are written.
- **The store is read with one copy per field**, slices of the text until a piece keeps
  them, not a copy and then a clone.
- **`kept` keeps the store's maps** and drops what is not reached in place
  (`BTreeMap::retain`), instead of copying 37k reached names and rebuilding every map;
  the lowered modules' pieces are then put in it (`Pieces::overlaid`), not it in theirs.
- **A helper's words are found when it is made** and kept in the store (`Helper::words`),
  as a function's are, instead of being scanned in every build.
- **A location's types**: the words around its name and value are scanned once.
- **`with_embedded_lines`** searches for `#` and then checks for `line `, a byte search,
  instead of setting up a search for `"#line "` at each of a hundred thousand directives.
- `inline_defs` is a hash map: it is looked up for every word of every file.

The C is the same byte for byte: all 206 files of an edit's build against a build with
`DZ_INCREMENTAL=0` and no record of the files, and the edit corpus
(`crates/dz/tests/incremental.rs`, `DZ_INCREMENTAL=verify`).

## What is left

`emit C` is still about twenty times the module's lowering, and what is left is the whole
program's, each build: reading the store (30), `kept` (35), the shared part of `assemble`
(52) and putting each file together in memory (14). None of it is per edit, so the next
way in is the first bullet of the original list: **an edit puts together only the files
whose inputs changed**, and the store is not read whole.

Most edits are inside bodies, as the scale edit is (it changes constants): every piece keeps
its name, and the names it reaches, and only the text of the edited module's functions,
locations and literals changes. For such an edit the instance owners, the declarations,
each file's copies, literals and locations, and what `kept` keeps, are all the last
build's. What needs working out, and what makes this a design and not a tuning:

- **The check that the structure is the last build's, without reading the store.** The
  lowered modules' fresh pieces are compared with the store's of the same names: the same
  names, each with the same words (those that name pieces), prototype, flags; every type,
  table, native and helper the same whole. But `kept` is reachability over the whole store:
  the merged pieces have the store's structure only if the store was itself closed under
  `kept` for the same lowered modules, which the first edit after a whole build is not
  (pieces only an old version of a lowered module reached are dropped then). Record with
  the store whether it is closed, and take the fast way only then; the build after a
  structural edit takes the slow way once.
- **Which files hold a changed text**: a location or literal is in every file that names
  it, and a copied function in every file that calls it. Record, per piece that can be in
  more than one file, the files it is in, written by the slow way.
- **The store read in part**: an index of each piece's byte range, or a store per module,
  so the few files put together again read only what they hold.
- The verify mode, the cleanup of stale files and the objects' reuse read `out.files` as
  every file, so they learn which were kept, as `Written` already does for writing.

Not worth it, measured: running `with_embedded_lines` on threads in `cbuild` made an edit
20 ms slower (glibc's allocator, freeing across threads, is the likely cause). It is now
3 ms, run only on the files written.

Done when an edit's `emit C` at 100 modules is within a few times the changed module's
lowering, with the C the same byte for byte as a whole build's (`DZ_INCREMENTAL=verify`).

## Where the code is

| What | Where |
|---|---|
| The emit step, its reuse loop, `#line`s, and the files it writes | `crates/dz/src/cbuild.rs`, `write` |
| Which files are on disk as last written | `crates/dz/src/cbuild.rs`, `Written`; `build/c/obj/dz/files` |
| `#line` renames | `crates/dz/src/build.rs`, `with_embedded_lines` |
| The pieces store and what an edit keeps of it | `crates/dz/src/reuse.rs` (`Records::store`, `Records::write`); `crates/dz_c/src/pieces.rs` (`Pieces::from_text`, `to_text`, `kept`, `overlaid`, `reach`, `only`) |
| Where the fresh pieces are merged with the store's | `crates/dz_c/src/lib.rs`, `emit`, after `program` |
| Putting the files together | `crates/dz_c/src/pieces.rs`, `assemble` and `in_parallel` |
| Each file's type definitions | `crates/dz_c/src/types.rs`, `TypeDeps`, `section` |
| How to measure | T-0403's file: callgrind with `--toggle-collect`, `perf` being unavailable here. Temporary timers (`eprintln!` under an environment variable) around each step, and a script that edits `m099` and takes the median of five builds; a binary built with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` for `callgrind_annotate` by line. A profile right after rebuilding `dz` lowers the whole program, since the records are keyed by the binary: build once before profiling |
