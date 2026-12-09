---
id: T-0496
title: A shared C folder used again counts as recently used
milestone: none
status: done
kind: bug
area: driver
---

`dz` marked a folder of the per-user C cache (T-0350: `c/std-<key>/`, and the C++ wrappers'
`wrap/std-<key>/`, T-0352) used by writing an empty `used` file over the empty one already
there. On Windows (NTFS, measured 2026-12-09) that leaves the file's time alone: two
`dz build --release --cc cl` runs 5 s apart left it at 00:20:24.896 both times. Pruning keeps
the 48 most recently used folders and any used within the hour, so a folder looked last
used when it was made. Once it was an hour old, the next build to make a folder could
delete it while another build was linking from it. One `tools/proto_t0495/run_options.py
--cc cl` run failed with `LNK1181` on `c/std-1c05a8404665c071/dz_rt.obj`, which was found
empty mid-run. Pruning is the only thing in `dz` or the bench scripts that deletes in the
cache, so it was pruning.

The same cache held 80 `std-*` folders, 50 of them empty: `remove_dir_all` on Windows can
empty a folder and fail to remove it, and each empty one took a place among the 48 by its
own time.

Done:

- `used` has its time set with `File::set_modified`, on every platform, in one `open` that
  `c_object_dir` and `wrap_dir` share.
- A folder with no `used` takes no place among those kept. An old one is removed again, and
  a new one, which another build is still making, is kept.
- Pruning reads a folder's time again just before removing it.
- A folder emptied but not removed needs nothing more: it is not new, so it prunes nothing,
  and its object is missing, so the build compiles it again into it.
- `std-src-*` folders still count among the 48: every build that links `std`'s objects uses
  them too, so they age with those objects.

## Where the code is

| What | Where |
|---|---|
| Making, marking and pruning the folders | `crates/dz/src/shared.rs` (`open`, `mark_used`, `last_used`, `prune`) |
| Who asks for them | `crates/dz/src/cbuild.rs` (`c_object_dir`, `c_std_sources`), `crates/dz/src/wrap.rs` (`wrap_dir`) |
| The tests | `shared.rs`: `a_folder_used_again_counts_as_recent` (fails on Windows with the old write), `a_folder_never_marked_used_does_not_count_toward_keep` |
