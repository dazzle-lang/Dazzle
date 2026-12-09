---
id: T-0517
title: A thread's region stack commits 1 MiB for a few KiB and gives 960 KiB back as its region ends: commit by doubling from 64 KiB
milestone: M22
status: done
kind: feature
area: memory
---

`short_threads` (`tests/bench_programs/short_threads`: 20,000 threads one after another, each
opening one region of a 1,000-element list) ran 1.07 to 1.18 times 0.4's time on Windows
(i5-13500, Windows 11, `cl` and `clang`), and slower than the same `dz` with regions off.

**Why.** A new thread's pool starts with nothing committed, though the reservation it takes
from the runtime's cache still has its first `SCOPE_MARGIN` committed. Its first region
committed a whole `SCOPE_COMMIT`, 1 MiB (`commit_to`, a `VirtualAlloc`), and as the region
ended, at a site the thread had not seen, `ended` trimmed the stack to the 64 KiB margin, a
`VirtualFree` of 960 KiB never touched: two system calls a thread, about 6 µs, that 0.4,
with no region stack, did not make. Linux pays the same two calls (an `madvise` for the
second), more cheaply.

**The fix.** `commit_to` doubles what is committed from `SCOPE_MARGIN` until it reaches
`SCOPE_COMMIT`, and from there grows by `SCOPE_COMMIT` as before, never past the whole MiB
above what is needed. A thread whose regions stay small commits only the margin, and their
endings give nothing back. A region that grows big pays four more commits (64, 128, 256, 512
KiB, then 1 MiB).

## The numbers

Windows, i5-13500, `cl`, `bench_memory.py`; `master` is ae60200b's std, the fix the same
`dz` with this change, `commit64k` the experiment that found it (`SCOPE_COMMIT` at 64 KiB).

`short_threads`, 31 runs, one sitting:

| Build | Run | / heap |
|---|---:|---:|
| heap (regions off) | 1.005 s | 1.00 |
| `master` | 1.100 s | 1.09 |
| `commit64k` | 1.005 s | 1.00 |
| the fix | 1.009 s | 1.00 |
| v040 | 1.036 s | 1.03 |

The programs a big region runs, 15 runs, `master` against the fix: `frame_temps` 0.287 against
0.287 s, `json` 0.184 against 0.185, `expr` 0.143 against 0.145, `frame_systems` 1.963
against 1.976; the same peak and page faults. Every other memory program, 5 runs: within the
noise, the same peak.

## Where the code is

| What | Where |
|---|---|
| How much the stack commits: `commit_to`, `SCOPE_COMMIT`, `SCOPE_MARGIN` | `crates/dz_project/src/std/memory/scope_pool.dz` |
| The trim at a one-off region's end: `ended`, `trim_stack` | the same file |
| A reservation kept for the next thread: `dz_native_pages_reserve` / `_release` | `crates/dz_c/src/runtime.rs` |
| The rule, in prose | `docs/memory.md`, section 2 |
| The benchmark | `tests/bench_programs/short_threads/` |
