---
id: T-0509
title: "json is 14% slower than 0.4 on Windows: find why and fix it"
milestone: M22
status: open
kind: feature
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

The likely question is therefore **whether a region should discard a large freed block's
pages when the region will reuse that memory at once**: a growing array frees its old block
and asks for a bigger one straight after. If the fix changes what a region keeps (its peak
memory), that is the user's call: give them the numbers, time and peak against v040, and
let them choose. A fix that only avoids discarding memory about to be reused at once can
land without asking.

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
