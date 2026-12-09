---
id: T-0507
title: A C++ wrapper's object renamed into the shared folder can fail on Windows
milestone: none
status: done
kind: bug
area: driver
---

Found on 2026-12-09 while testing T-0496. `wrap.rs`'s `run` compiles each C++ wrapper to
`<unit>.o.<pid>.tmp` beside its object in the per-user cache (`wrap/std-<key>/`, T-0352) and
renames it onto `<unit>.o`. On Windows, under `cargo test -p dz`, a compile succeeded and
then both renames, the object's and its `.d` file's, failed: `dz` said `cannot write
…\wrap\std-<key>\<unit>.o` and left both temporary files in the folder (`m52_4`, `s19`,
`m52_66` and `c39`, in jolt's and cppinterop's folders). It failed `every_example_builds`
(jolt), `every_program_frees_everything_it_allocates` (cppinterop) and, most likely,
`cpp_hazards_panic_where_each_flag_says`, which ran at the same time. It also happened with
the `shared.rs` from before T-0496, so it is not that change.

The error was thrown away, so what Windows said is not known. The leftover files had no
destination in the way (`m52_66` had no `.o` and no `.d`), so the new files themselves were
held open: a rename fails with "access denied" or a sharing violation while another process
has the file open without sharing delete, and the virus scanner and the search indexer
open a file as soon as it is written. Both renames of one unit failed together, after a
compile that wrote both files within seconds, which fits a scan of the new files.

Not reproduced: the three tests run together on an empty cache (`DZ_CACHE_DIR`), about
3,300 wrapper compiles, logged every failed rename and logged none, and a run of the whole
`run` binary on an empty cache was stopped before finishing with none logged either. The
failures came while the whole `dz` suite ran, a heavier load.

Done:

- `shared::rename` retries a rename Windows refuses (`ERROR_ACCESS_DENIED`,
  `ERROR_SHARING_VIOLATION`, `ERROR_LOCK_VIOLATION`) every 25 ms for up to 2 s, which is
  what passes once the scanner closes the file. Elsewhere it is `std::fs::rename`.
- `run` renames through it, the object and its `.d`; skips the rename when the object is
  already there (another build put it there first, from the same text, and may be linking
  it); removes both temporary files whatever happened; and the error says what the OS said.
- `shared::replace` (sources, stamps, failures) retries through it too, after the check that
  the file already holds the same contents.

Checked: `cargo test -p dz --no-fail-fast` on Windows with the fix, on an empty cache (3,959
wrapper objects compiled), passed whole, the three tests above with it, and left no
temporary file in the cache. One run: the failure was never reproduced here, so that it
passes says less than it would have. If a rename still fails, the message names the OS
error.

## Where the code is

| What | Where |
|---|---|
| The wrappers' compiles and the rename onto each object | `crates/dz/src/wrap.rs`, `run` |
| The rename that retries, and what counts as refused | `crates/dz/src/shared.rs`, `rename`, `refused` |
| Writing a shared file through a temporary one | `crates/dz/src/shared.rs`, `replace` |
| The C objects' own placing, by hard link (not changed) | `crates/dz/src/cbuild.rs`, `Done::Shared` |
