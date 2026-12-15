---
id: T-0509
title: "json is 14% slower than 0.4 on Windows: find why and fix it"
milestone: M22
status: done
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

### Found and fixed on the i7-7700 (2026-12-14)

`master` at 22fdd26f against v040 on the i7-7700 (Windows 10 19045, `cl` 19.51, clang 21.1.8).
The record, with every table, is `tests/bench_programs/frame_systems/windows-json-2026-12-14.md`.

- **The program is level with 0.4 now** (`bench_memory.py`, 11 runs): 0.283 against 0.298 s
  with `cl`, 0.259 against 0.265 with clang, at 148.2 against 172.9 MiB and 38,200 against
  60,100 faults. T-0489 and what came after it closed the 14%.
- **Its parse is not:** 115.7 against 92.8 ms (`cl`, each phase timed, 11 runs), 21 to 25 ms
  in every run, with fewer faults than 0.4 (26,000 against 31,600). The profile put the extra
  time in the code that writes into fresh memory (`Parser::object`, `number`, `alloc`).
- **It is where the stack's pages come from.** With the regions on heap chunks instead (an
  experiment), the parse took 0.4's time with the same 26,000 faults; reusing holes, the
  doubling and the number of commits moved nothing. A C program touching 128 MiB showed it
  alone: on Windows 10 a page committed into a range reserved earlier, as the stack's and the
  slots' are, costs 1.6 to 1.8 µs at its first touch, one in a range reserved and committed in
  one call 0.65 to 0.75, as `malloc`'s. This was the 2026-12-08 profile's "each fault costs
  about twice as much".
- **The fix: placeholders** (Windows 10 1803). The stack and the slots are each reserved as a
  placeholder; a commit splits its range out and replaces it with a piece, reserved and
  committed at once. A trim gives the pieces inside its range back to placeholders, joined,
  so growth there is pieces again. No system call crosses from one piece to the next, so each
  native walks its range, reading each allocation with `QueryVirtualMemoryInformation`
  (0.85 µs; `VirtualQuery` walks page tables, 1.3 ms on 128 MiB committed). Only `dz_c`'s
  runtime changed: `std`, the natives' contract and what a region commits are the same.
- **Why a piece is cheaper, and its cost in pages:** Windows maps pages written in order in a
  piece, past its first 64 KiB, a whole aligned 64 KiB at a fault. So a piece being filled
  holds up to 15 committed pages beyond the last one written: 79 to 93 pages (316 to 372 KiB)
  in `ecs_frames`' forms that grow eight slots at once, under the pins' tolerance and
  `bench_ab`'s mark. Every other pattern tried took the same pages both ways.
- **After:** `json`'s parse 113.2 ms against `master`'s 142.9 and v040's 112.1, the whole run
  326.5 ms against 356.9 and 378.0. The natives cost more: `json` spends 14.5 ms in them where
  it spent 9.1, most of it giving 167 MiB back at its end, one call a piece.

`bench_ab.py --cc clang --runs 7`, `master` (base) against the fix (head):

| program | ms before | ms after |  | MiB before | MiB after | faults before | faults after | changed |
|---|---|---|---|---|---|---|---|---|
| astar | 625.2 | 592.5 | 0.948x | 10.1 | 10.1 | 7666 | 7682 | time better |
| double_buffer | 1581.1 | 1614.0 | 1.021x | 11.9 | 11.9 | 4695 | 4716 | time worse |
| double_buffer run | 1487.0 | 1513.8 | 1.018x | 8.7 | 8.8 | 3157 | 3169 |  |
| ecs | 300.5 | 295.3 | 0.983x | 3.3 | 3.3 | 911 | 916 |  |
| ecs_frames | 545.3 | 558.6 | 1.024x | 13.1 | 12.6 | 3938 | 3989 | time worse, memory better |
| ecs_frames fresh alone | 527.1 | 563.7 | 1.069x | 11.4 | 11.8 | 3106 | 3198 |  |
| ecs_frames kept lent | 482.0 | 491.9 | 1.021x | 12.2 | 12.3 | 3378 | 3382 | time worse |
| ecs_frames kept alone | 560.4 | 527.7 | 0.942x | 10.2 | 10.6 | 2816 | 2894 |  |
| ecs_frames fresh buffered | 510.7 | 518.5 | 1.015x | 11.9 | 12.3 | 3150 | 3248 |  |
| ecs_frames kept buffered | 529.4 | 491.5 | 0.928x | 11.8 | 12.2 | 3136 | 3219 |  |
| expr | 245.5 | 218.9 | 0.892x | 85.0 | 85.0 | 22339 | 22326 | time better |
| frame | 428.5 | 428.6 | 1.000x | 3.9 | 4.0 | 1177 | 1181 |  |
| frame_systems | 5878.6 | 5724.6 | 0.974x | 21.3 | 21.3 | 13742 | 13770 |  |
| frame_temps | 483.6 | 495.5 | 1.025x | 6.8 | 6.9 | 2701 | 2717 |  |
| generics | 989.0 | 1011.0 | 1.022x | 14.9 | 15.0 | 5027 | 5064 |  |
| json | 389.0 | 362.6 | 0.932x | 148.2 | 148.4 | 38179 | 38223 | time better |
| load_once | 288.4 | 307.6 | 1.067x | 131.8 | 131.8 | 96358 | 96369 |  |
| nbody | 1292.2 | 1258.5 | 0.974x | 3.6 | 3.6 | 986 | 990 |  |
| parse_then_build | 852.2 | 851.5 | 0.999x | 171.6 | 171.6 | 95375 | 95388 |  |
| raytrace | 1183.5 | 1141.1 | 0.964x | 4.2 | 4.3 | 1252 | 1258 |  |
| short_threads | 2876.7 | 2762.5 | 0.960x | 3.3 | 3.3 | 71536 | 71620 |  |
| words | 323.7 | 320.2 | 0.989x | 27.8 | 27.8 | 8917 | 8924 |  |

Three rows are marked worse in time: `double_buffer` (1.021x), `ecs_frames` (1.024x) and
`ecs_frames kept lent` (1.021x). The natives cost `double_buffer` 0.5 ms more of its 1,600,
and `ecs_frames` in those two forms 0.02 ms, which commits 0.1 MiB through them; the rows are
under the 3% the same build on both sides reaches on Windows, and `ecs_frames`' other forms
moved both ways. Again, with 11 runs:

| program | ms before | ms after |  | MiB before | MiB after | faults before | faults after | changed |
|---|---|---|---|---|---|---|---|---|
| double_buffer | 1551.1 | 1513.1 | 0.975x | 11.9 | 11.9 | 4694 | 4718 |  |
| double_buffer run | 1381.2 | 1468.7 | 1.063x | 8.7 | 8.8 | 3158 | 3168 |  |
| ecs_frames | 509.9 | 522.4 | 1.024x | 12.5 | 12.5 | 3992 | 3991 |  |
| ecs_frames fresh alone | 494.7 | 498.3 | 1.007x | 11.4 | 11.8 | 3104 | 3197 |  |
| ecs_frames kept lent | 459.9 | 450.5 | 0.979x | 12.3 | 12.3 | 3379 | 3380 |  |
| ecs_frames kept alone | 464.1 | 538.9 | 1.161x | 10.2 | 10.6 | 2809 | 2891 |  |
| ecs_frames fresh buffered | 476.9 | 475.4 | 0.997x | 11.9 | 12.3 | 3144 | 3244 |  |
| ecs_frames kept buffered | 587.0 | 472.8 | 0.805x | 11.9 | 12.2 | 3128 | 3221 | time better |
| json | 354.9 | 385.7 | 1.087x | 148.1 | 148.4 | 38179 | 38223 |  |
| parse_then_build | 675.4 | 667.9 | 0.989x | 171.6 | 171.6 | 95374 | 95389 |  |

None is marked worse there, and that run is mostly noise (the same builds put `ecs_frames
kept alone` at 1.161x and `kept buffered` at 0.805x). With the load lighter, the fastest of 11
runs: `json` 0.916 of `master`'s time, `parse_then_build` 0.928, `double_buffer` 1.013,
`ecs_frames kept alone` 0.978 (the record, section 8).

The machine was not quiet: a Vite dev server kept about two threads busy throughout, and a
game more for the last hour, so the times above are slower than on 2026-12-09 and differ from
table to table; each table alternates its sides.

**Not measured on Windows 11.** The i5-13500 never showed the gap. If its pages fault at one
cost wherever they came from, the fix costs it what the natives cost (about 5 ms of `json`'s
180) and buys nothing: T-0658 measures it there.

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
| The Windows pages natives: placeholders, pieces, the walks (`dz_pages_map`, `dz_native_pages_commit`, `_decommit`, `_discard`, `dz_pages_unmap`) | `crates/dz_c/src/runtime.rs`, after `dz_native_sleep_nanos` |
| The pool that calls them: `dz_native_pages_reserve`, `dz_native_pages_release`, the cache of four (`DZ_PAGES_CACHED`) | `crates/dz_c/src/runtime.rs`, after the natives |
| Where memory comes from at run time, per system | `docs/memory.md` |
| The earlier profiles and numbers | `tests/bench_programs/frame_systems/windows-stack-2026-12-08-evening.md`, `windows-2026-12-09.md`; T-0480 |
| What was found and measured, the fix's costs | `tests/bench_programs/frame_systems/windows-json-2026-12-14.md` |
