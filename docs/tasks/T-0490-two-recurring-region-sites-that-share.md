---
id: T-0490
title: Two recurring region sites that share a table entry give their memory back every frame
milestone: M22
status: done
kind: bug
area: runtime
---

The run recorded after T-0486 had `frame_systems` at 4.39 s with clang, where the same code
built by hand ran in 3.62 s. The two binaries had the same code; the slow one took 612,155
page faults to the fast one's 6,898. Each region carries its site, a hash of where its block
is, by which the region stack tells a region that recurs from a one-off (D-0156,
`docs/memory.md` section 3). The sites a thread had ended were a table of 512 words indexed
by `site % 512`, one slot a site, and the hash took the source file's absolute path. Built
in `target/bench_programs/frame_systems`, where the benchmark tool builds it, two of its nine
sites, both opened every frame, shared slot 141: each ending pushed the other out, so every
ending was a first, and gave its memory back, to be faulted in again the next frame. Built
anywhere else, they did not. So whether a program paid for it depended on the folder it was
built in, and every recorded run of `frame_systems` had paid. FNV-1a's low bits mix poorly
and every site's lowest bit is set, so the 512 slots were 256 in effect.

Done:

- `ScopePool::recurs` and `seen` (`std/memory/scope_pool.dz`) look in up to
  `SCOPE_SITE_PROBES` (8) slots from a site's own, and a site goes in the first free one;
  only a site that finds all eight taken pushes out the one in its own slot. Bounded, so a
  region's end costs the same however full the table is.
- A site's key is `module:path:line:column`, the path the file's inside its module's folder
  with `/` between (`open_region` in `crates/dz_c/src/lower.rs`): a program's sites are the
  same wherever it is checked out and on every system, so a run on one machine shows what
  another's does.
- `tests/run/region_stack` has a seventh rule: `frame_a` and
  `second_frame_sharing_its_slot`, at a line and with a name whose keys share slot 481,
  each fill 64 MiB on every frame, in turn. With the old table each ending gave back 64 MiB
  ("two recurring sites in one slot keep it false"); now neither gives anything back.

`frame_systems` built by the benchmark tool: 3.62 s and 6,899 page faults, from 4.39 s and
612,155. The Windows run's extra page faults in `json` (T-0480) were measured with the old
keys, on another folder; a Windows run after this one says whether they were the same.

## Where the code is

| What | Where |
|---|---|
| The table | `crates/dz_project/src/std/memory/scope_pool.dz` (`SCOPE_SITES`, `SCOPE_SITE_PROBES`, `recurs`, `seen`) |
| The site's key | `crates/dz_c/src/lower.rs` (`open_region`) |
| The test | `tests/run/region_stack/src/main.dz` (rule 7, `sharing`) |
| How it works | `docs/memory.md` sections 1 and 3 |
