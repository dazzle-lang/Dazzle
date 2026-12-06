---
id: T-0403
title: Emitting C is a third of a 100-module debug build, and 458 ms after a one-module edit
milestone: none
status: done
kind: bug
area: codegen
---

`tools/bench_scale.py` at 100 modules (51,000 lines), debug, clang, commit fec3498b,
2026-12-05 (`tests/bench_programs/SCALE.md`):

| Phase | From clean | A leaf module changed |
|---|---:|---:|
| emit C | 1,562 ms | 458 ms |
| instantiate generics | 491 ms | 15 ms |
| ownership | 277 ms | 19 ms |
| type check | 216 ms | 206 ms |
| placement | 196 ms | 195 ms |
| build stamp | 60 ms | 52 ms |
| Dazzle's own phases, all | 2.94 s | 1.08 s |

The C++ emitter it replaced took 690 ms from clean on the same project (2026-11-29), and
Dazzle's own phases after a leaf edit were 0.56 s, where they are 1.08 s now. With the
bundled TCC the C compiler is almost free, so `emit C` is the largest part of what someone
waits on: 3.2 s from clean, 1.20 s after any edit, against Rust's 0.23 s (a crate per module,
leaf changed) or 0.60 s (one crate).

After a leaf edit, T-0197's reuse should lower only the changed module, so 458 ms suggests
work done for every module regardless: candidates are `with_embedded_lines` over every file
(debug builds have `#line` directives), reading each old file back to compare, or the
lowering itself not being selected. Measure first: `dz build --timings` on
`target/scale/100/dazzle` after `python3 tools/bench_scale.py generate 100 target/scale/100`,
editing `m099`, and a profile (`perf record`) of that build.

## Progress (2026-12-05)

The first round, measured like for like on one copy of the 100-module project, the bundled TCC,
the median of three (`emit C` in `dz build --debug --timings`; the benchmark's 1,562 and
458 ms above were on a busier machine, against 1,104 and 385 ms here):

| | before | after |
|---|---:|---:|
| from clean | 1,104 ms | 996 ms |
| a leaf module changed | 385 ms | 225 ms |

The C written is the same, byte for byte, from clean and after an edit. What changed:

- A function's words (the identifiers its text holds, sorted, each once) are found when it is
  lowered and kept in the pieces store (`FnPiece::words`, a fifth field; a store of four is
  read as none, so the first build after the change lowers everything). `Pieces::reach`
  and `pieces::assemble` read them, rather than scanning megabytes of C again for every file.
- Every set and map those two ask millions of times is an Fx hash (`crates/dz_c/src/fast.rs`),
  not SipHash or a `BTreeMap`; `reach` looks each name up once, in one map that says which
  pieces hold it.
- `types::sanitize` asks a `match` whether a name is a C keyword, not a list in order.

Where an edit's 225 ms goes now: assemble every file 120 ms (the edit's module is lowered in
7 ms), `Pieces::kept` 37 ms, reading the store 31 ms, `#line` directives 18 ms. Assemble
remakes each of the program's 200 files, though only the files whose inputs changed differ:
keeping each file's inputs' hash with the store and reusing the file when they match is the
next step. `format!`ing every declaration and each file's `String` growing are most of
what is left inside it.

From clean, lowering is 720 of the 996 ms: `Lower::function` is two thirds of the
instructions; `Gen::mangle` (280 M instructions, from `c_ty`, 51,000 calls) and
`moved::idents` (about 640 M) are the largest parts of it that are not the lowering itself,
and allocation (`malloc`, `memcpy`) runs through all of it. Profile with callgrind,
`--toggle-collect='dz_c::emit'` (`perf` is not allowed on the machine this was measured on),
on a binary built with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`; build twice first,
since a new binary's store key differs and its first build lowers everything.

## Second round, and done (2026-12-06)

| `emit C`, 100 modules, debug, the TCC | start | first round | second round |
|---|---:|---:|---:|
| from clean | 1,104 ms | 996 ms | 588 ms |
| a leaf module changed | 385 ms | 225 ms | 165 ms |

From clean is under the C++ emitter's 690 ms. The C is the same byte for byte throughout,
in debug from clean and after an edit, and in release and shipping from clean.

- No body is deep-copied: `request`, its queue, `Gen::bodies`, `fn_body`, `member_body`,
  `requested_body` and a call's defaults hold a `BodyRef`, borrowed from the checker or an
  instance, or made here behind an `Rc`. The copies were a third of a clean emit.
- `moved::idents` looks behind each word by bytes, and `c_identifiers` counts in an Fx
  map; a struct's signature is borrowed where it was cloned.
- `assemble` reads the stored words in place, makes each location's and literal's line
  once, and puts the files together on up to eight threads; `types::section` finds types
  by hash.
- `with_embedded_lines` jumps from `#line` to `#line`. Doing it on threads in `cbuild`
  was slower, and is not done.

Measuring it found the benchmark itself slowing the builds it timed: `build_memory.py`
sampled memory every 10 ms during them, and reading `smaps_rollup` walks a process's page
tables under its memory map's lock, which made `emit C` 50% slower at 100 modules. Builds are
now timed unwatched, and their memory taken from one more build. The 1,562 and 458 ms above
were measured that way; 1,104 and 385 ms is the same build unwatched.

Dazzle at 100 modules, timed unwatched (`tests/bench_programs/SCALE.md`, 2026-12-06): with the
TCC, 2.07 s from clean and 0.84 s after any edit, where the page said 3.2 and 1.20; release
8.3 s and 1.41 s, where it said 9.7 and 1.84. The site's at-scale tables have these; Rust was
not built again (the user's call, to save time), so its columns are from the watched run.

An edit's `emit C` is still far from the changed module's 7 ms of lowering: every file is
put together again. That is T-0424, which says where the 165 ms go.

Done when `emit C` from clean is back at or under the C++ emitter's 690 ms, and after a leaf
edit it costs what lowering one module costs, with the page's at-scale table measured again.

## Where the code is

| What | Where |
|---|---|
| The emit step, its reuse loop and the files it writes | `crates/dz/src/cbuild.rs`, the function ending in `timings.lap("emit C", …)` |
| `#line` renames applied to every file | `crate::build::with_embedded_lines`, `crates/dz/src/build.rs` |
| What an edit may reuse | `crates/dz/src/reuse.rs` (`Records`, `select`) |
| The lowering | `crates/dz_c/src/` (`lower.rs`, `types.rs`, `moved.rs`) |
| A function's words, what an edit keeps of the store, the files | `crates/dz_c/src/pieces.rs` (`FnPiece::new`, `Pieces::reach`, `Pieces::kept`, `assemble`) |
| The fast hash | `crates/dz_c/src/fast.rs` |
| The benchmark | `tools/bench_scale.py` |
