---
id: T-0509
title: "json is 14% slower than 0.4 on Windows: find why and fix it"
milestone: M22
status: open
kind: bug
area: memory
---

`json` (`tests/bench_programs/json`: parse a 17 MB document into a tree of strings and lists,
turn it into records, write them back) runs slower on Windows than 0.4 did, and the gap has
grown as the region stack was finished: 7% on 2026-12-08 morning, 10% that evening, 14% on
2026-12-09 (0.370 s against v040's 0.324, `cl`, i7-7700; the records are in
`tests/bench_programs/frame_systems/windows-stack-2026-12-08-evening.md` and
`windows-2026-12-09.md`). On Linux `json` is not slower than 0.4. Every other program the
region stack touches is level with 0.4 on Windows or faster (`frame_systems` 0.44 of its
time), so this one is worth understanding, not just accepting. Split from T-0480 (the user's
call, 2026-12-09), which measured the rest of the region stack on Windows.

This task is for a session on the user's Windows PC: it is the one machine that shows it.

## What is known

From the evening of 2026-12-08 (T-0480), profiled with Visual Studio's collector and decoded
by `xperf` with Microsoft's public symbols:

- **The difference is page faults, not instructions.** Kernel time was 13–19 ms more a run
  (`ntoskrnl.exe` 60.8 against 41.8 ms), and `KiPageFault` 11.4% of the run against 7.9%,
  though `now` takes fewer faults (43 thousand against 60 thousand): each costs about twice
  as much, about 1.0 µs against 0.44.
- **Most faults are in `json_Parser__object__o`**, writing into arrays as they grow.
- **`now` gives pages back that it then needs again:** `DiscardVirtualMemory`, from
  `ScopeArena::discard`, gives back every freed large block's pages in a region that does
  not recur, which `json`'s does not (2.5% of the run), and `VirtualFree` when the region
  ends (2.3%). A discarded page stays committed, so the next write to it faults in a zeroed
  page, and Windows zeroes pages at a cost the process does not see in its own time.
- **v040 paid `HeapReAlloc` and `HeapFree` instead** (13% of its run), which keeps pages it
  has touched.
- Linux callgrind: `now` runs 0.7% more instructions than 0.4 on `json`, so the code path
  both share is not it.

### Since then: not on another Windows machine, and not the discard on `master` (2026-12-09)

A session on the user's other Windows PC (i5-13500, Windows 11 26100, `cl` 19.38) at
ae60200b, `master` after T-0489's 24-byte `String` (c021b088), which came after the profile
above and cut `json`'s peak from 167.5 to 151 MiB:

| Program | v040 | `master` | `master`, no discard | `master` / v040 |
|---|---:|---:|---:|---:|
| json | 0.200 s, 173.6 MiB, 60382 faults | 0.181 s, 151.4 MiB, 39075 | 0.179 s, 151.3 MiB, 39074 | 0.91 |
| parse_then_build | 0.435 s, 326.3 MiB, 132092 | 0.365 s, 174.7 MiB, 96267 | 0.366 s, 174.6 MiB, 96268 | 0.84 |
| words | 0.185 s, 33.6 MiB, 15171 | 0.176 s, 30.7 MiB, 9752 | 0.175 s, 35.3 MiB, 9307 | 0.95 |
| frame_systems | 6.326 s, 20.2 MiB, 824111 | 1.996 s, 24.3 MiB, 11965 | 2.010 s, 24.3 MiB, 11740 | 0.32 |

`bench_memory.py --cc cl --runs 9`; "no discard" is `master` with `SCOPE_DISCARD` set past
any size, an experiment not kept. So:

- **The gap is not on every Windows machine.** Here `json` runs in 0.91 of v040's time (11
  runs: 0.181 against 0.199), with fewer faults and less memory.
- **`json` on `master` hardly discards:** with no discard its faults and peak are the same to
  one in 39 thousand. Whatever the i7-7700 still pays, if it still pays it, is not
  `DiscardVirtualMemory` from `ScopeArena::discard`; `VirtualFree` at a region's end is the
  other suspect above. Discarding does keep `words`' peak down (30.7 against 35.3 MiB).

The i7-7700 session should therefore first measure `master` against v040 there, step 2
below: T-0489 may have closed the gap. If it has, close this task with the numbers. If not,
profile from scratch (step 3): the hypothesis below was formed before T-0489.

The likely question was therefore **whether a region should discard a large freed block's
pages when the region will reuse that memory at once**: a growing array frees its old block
and asks for a bigger one straight after. If the fix changes what a region keeps (its peak
memory), that is the user's call: give them the numbers, time and peak against v040, and
let them choose. A fix that only avoids discarding memory about to be reused at once can
land without asking.

### Again on the i5-13500, with each phase timed (2026-12-14)

`master` at 75ee39e0 against v040, on the i5-13500 (`bench_memory.py --runs 11`):

| Compiler | v040 | `master` | `master` / v040 |
|---|---:|---:|---:|
| `cl` | 0.199 s, 173.7 MiB, 60386 faults | 0.182 s, 149.1 MiB, 38408 | 0.91 |
| clang 21.1.0 | 0.186 s, 173.7 MiB, 60381 faults | 0.163 s, 149.1 MiB, 38406 | 0.88 |

Each phase timed with `Instant` in a scratch copy of the program (`cl`, median of 11 runs, ms):

| Phase | v040 | `master` |
|---|---:|---:|
| generate | 29.1 | 20.9 |
| parse | 64.0 | 66.5 |
| `to_records` | 24.1 | 19.4 |
| `to_json` | 45.7 | 36.2 |
| checksum | 12.0 | 12.2 |
| free the tree, records and output (end of scope) | 16.7 | 21.4 |
| free the input text | 0.6 | 1.0 |

- Only parsing (+2.5 ms) and freeing at the end of the scope (+4.7 ms) are slower than v040.
- About 26,000 of `master`'s 38,400 faults are taken while parsing (v040: 31,600 of 60,400),
  counted by stopping the program after each phase.
- The slower freeing was not profiled. The pages a region gives back when it ends
  (`VirtualFree`) are the suspect, not confirmed.

This machine did not show the gap on 2026-12-09 either, so this says nothing about the
i7-7700, and the task stays open for it. Look at these two phases first there.

## How to work on it

1. `git pull`; build `target/release/dz.exe` from `master`; v040's `dz.exe` is at
   `C:/dz/v040/dz.exe` (if not: `git worktree add ../dz-v040 v0.4.0`, build it there, copy
   it). A Developer PowerShell, so `cl` is on the path.
2. Reproduce: `python tools/bench_memory.py --cc cl --runs 5 --build v040=C:/dz/v040/dz.exe
   --build now=target/release/dz.exe json`. Expect `now` about 1.14 of v040.
3. Before changing code, confirm where the time goes with the same profiler as T-0480 (its
   evening file, "The kernel's part", has the commands): page faults by function, and
   `DiscardVirtualMemory` / `VirtualFree` calls by caller.
4. Try the cheapest change first: no discard for a block whose region is still open and
   whose size the region asks for again (or no discard below some size), and measure `json`,
   `frame_systems`, `parse_then_build` and `words` against v040 and against `master`, time,
   peak and page faults. A change that helps `json` and costs `frame_systems` is not a fix.
5. Keep each run to the user's limit, about 15 minutes; `--runs 5` is enough.

One commit for the task: the change, its tests, the numbers in a
`tests/bench_programs/frame_systems/windows-json-<date>.md`, and this file. Push only when
the user says. Linux must still pass `cargo test --workspace --no-fail-fast` (CI checks it);
a change to `std` runs the whole suite.

## Where the code is

| What | Where |
|---|---|
| The benchmark | `tests/bench_programs/json/` |
| The tool | `tools/bench_memory.py` |
| A freed large block, and whether its pages are discarded: `free_large`, `discard` | `crates/dz_project/src/std/memory/scope_arena.dz` |
| The pool of large blocks: `take_large`, `give_large`, `discarded` | `crates/dz_project/src/std/memory/scope_pool.dz` |
| `pages_discard` on Windows (`DiscardVirtualMemory`) and `VirtualFree` | `crates/dz_c/src/runtime.rs` |
| Where memory comes from at run time, per system | `docs/memory.md` |
| The earlier profiles and numbers | `tests/bench_programs/frame_systems/windows-stack-2026-12-08-evening.md`, `windows-2026-12-09.md`; T-0480 |
