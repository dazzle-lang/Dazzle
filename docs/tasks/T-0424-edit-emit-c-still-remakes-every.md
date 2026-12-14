---
id: T-0424
title: An edit's emit C still remakes every file: 165 ms at 100 modules where the module's lowering is 7 ms
milestone: none
status: done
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

## 2026-12-14: an edit puts only its texts into the files

The same edit, the second in a row to the same module, median of three, `--timings`:

| | `emit C` ms | total ms |
|---|---:|---:|
| master (6390067a) | 149 | 787 |
| this change | 12 | 629 |

An edit lowers its modules, as before, and then, where it can, it does not put the files
together at all. It puts the text of each piece that changed into the files the last build
wrote, in place. `crates/dz_c/src/layout.rs` says why that is the same C as putting them
together:

- **Shape and text.** `pieces::assemble` decides which files hold what, their
  declarations, their copies, their literals and locations, and their order. It decides
  from a piece's *shape* alone: a function's module, instance, flags, prototype and the
  words it names; a helper's the same; a literal's and a location's name; the types,
  tables and natives whole. A piece's *text* (a body, a literal's bytes, a location's
  value) it only copies into the file. So when the pieces an edit lowered have the shapes
  of those the last build lowered, the same names, the files differ from the last build's
  only where those texts are.
- **Closed.** `kept` is reachability over the store. A store gives the same files to the
  same shapes only if the store is closed: what `kept` keeps of it for those modules is
  everything in it. The first edit after a whole build is not closed (the store holds what
  an older version of a lowered module reached), so that build puts the files together
  whole. It records that the result is closed when the pieces it lowered are all in the
  store with the same shapes. A build that only puts texts in leaves the store closed.
- **Where each text went.** A build that puts the files together writes, in
  `modules-<key>/layout`, which lowered modules it was for, a hash of everything else
  `assemble` read (the module order, the prelude, the program's tables and the profile),
  the `#line` renames' hash, each file's size and time once written, and where each
  lowered piece's text went: which files, at which index of the file's places. The next
  build takes the fast way when all of that is as it was, every file is on disk as
  written, and the pieces it lowered have the last ones' names and shapes.
- **Putting a text in.** Each changed text, renamed as `with_embedded_lines` does (which
  works on one line at a time and keeps no state), is found in each file that holds it.
  It must be there exactly once, or the build puts the files together whole. It is then
  replaced by the new text, renamed. A changed piece in `dz_glue.c` takes the slow way:
  that file is not one the layout follows.
- **The store is in two parts**: `pieces`, the rest, which a fast build does not touch,
  and `pieces.lowered`, the pieces it lowered, which it rewrites. Reading the store, `kept`
  and `assemble` are not done at all.
- A piece's words, which decide its shape, leave out numbers: an edited constant is not a
  new name. The C is the same, since words are only looked up as names.

Held by `DZ_INCREMENTAL=verify`: when a build put only texts in, it also puts the files
together whole and fails if any differs. When they agree it says so, as "the edit's texts
put into N of the files made what putting them together whole does". The edit corpus has
scenarios where the edit is the second in a row (`warm`). Each one says whether its edit
must take the fast way (`fast`): a body edit in a leaf, and in the root, must; the first
call of a method, which adds a piece, and a generated file changed by hand must not. A
whole build's C is the same as master's byte for byte, all 207 files.

An edit that moves lines does not take the fast way. A location's name is a hash of what it
says, its line among it, so the names change, and emit C is 149 ms again. When the lines it
moves are above a generic item, the edit also places, checks and lowers far more than its
module: 2.1 s against 0.6 s. Both are T-0650.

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
| The pieces store and what an edit keeps of it | `crates/dz/src/reuse.rs` (`Records::store`, `lowered_store`, `layout`, `Records::write`); `crates/dz_c/src/pieces.rs` (`Pieces::from_text`, `to_text`, `kept`, `overlaid`, `without`, `reach`, `only`) |
| Lowering, then putting together or putting texts in | `crates/dz_c/src/lib.rs`: `lower`, `Lowered::spliced`, `put_together`, `Store` |
| Shape against text, closedness, the layout and putting a text in | `crates/dz_c/src/layout.rs`: `Layout`, `changed_texts`, `splice`; `pieces.rs`: `Text`, `Pieces::text`, the places `assemble` records |
| The fast way's checks and writes in the build | `crates/dz/src/cbuild.rs`, `write` (`spliced`, `on_disk`) |
| Putting the files together | `crates/dz_c/src/pieces.rs`, `assemble` and `in_parallel` |
| Each file's type definitions | `crates/dz_c/src/types.rs`, `TypeDeps`, `section` |
| How to measure | T-0403's file: callgrind with `--toggle-collect`, `perf` being unavailable here. Temporary timers (`eprintln!` under an environment variable) around each step, and a script that edits `m099` and takes the median of five builds; a binary built with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` for `callgrind_annotate` by line. A profile right after rebuilding `dz` lowers the whole program, since the records are keyed by the binary: build once before profiling |
