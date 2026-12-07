---
id: T-0473
title: Should regions keep the arrays a growing HashMap frees? Memory for speed, measured on Windows
milestone: M22
status: open
kind: feature
area: memory
---

**The question (2026-12-07), the user's to settle.** T-0471 keeps the large blocks a region
holds when it ends, for the next region, when their size recurs. What a region frees while it
is *open* still goes to the heap. A `HashMap` grows by taking its new array and then freeing
the old one, so a map built in a region, a pathfinding query's say, still `malloc`s and
`free`s every array it grows through, on every query and every frame; only its final array
is kept. The user's aim is a game whose systems spike and idle (pathfinding in a factory
game, 10 MiB one frame, nothing for a few, then again) without the program managing its
memory.

**Measured on Linux** (`tests/bench_programs/frame_systems`, `tools/bench_frame_systems.py`,
a Ryzen 7 H 255, glibc 2.41, 600 frames, median of 7):

| Build | Frame p50, clang | Frame p50, gcc | Page faults | Large `malloc`s | Peak |
|---|---:|---:|---:|---:|---:|
| heap | 7.02 ms | 5.21 ms | 327k | 10,380 | 17.5 MiB |
| regions, master | 7.00 ms | 5.12 ms | 399k | 12,821 | 17.7 MiB |
| regions, T-0471 | 7.12 ms | 5.22 ms | 355k | 6,943 | 18.0 MiB |
| T-0471 and blocks freed while open kept too | 6.76 ms | 4.93 ms | 111k | 1,902 | 25.9 MiB |

Keeping the blocks freed while a region is open too (the admission rule of T-0471 applied
to `free_large` as well as to `release`) takes 69% of the page faults and 73% of the large
`malloc`s away, and 4% off the median frame, at 46% more peak memory here, 29% on `astar`
(7.6 to 9.8 MiB) and 16% on `roguelike_frames`: T-0117's gate, peak within 10% of the
heap's, refuses it, as it refused T-0104's size classes for the same reason. On Linux glibc
already gives a freed large block back from its own heap, so the faults it saves are cheap;
on Windows a block over about 1 MiB is `VirtualAlloc`'d and `VirtualFree`d each time, its
pages faulted in and zeroed, which is why `frame_temps` went from 2.12 to 0.53 ms there and
only from 0.465 to 0.444 here.

**What decides it:** the same measurement on Windows, the user's i7-7700 (2026-12-07), of
v0.4.0's `dz` (whose regions are master's), T-0471's, and the variant's, from branch
`reuse-region-blocks-keepfreed`, built by the release workflow. If the variant's gain there
is large, the options are: relax the gate's 10% for this; or keep freed blocks under a cap,
a fraction of what the thread's regions held when they last ended, so the peak has a ceiling
the user picks; or leave it. If it is small, close this as not worth the memory.

## How to measure it on Windows

On the user's Windows PC (an i7-7700, 24 GB, about 30 GB of disk free; Rust and Visual
Studio's build tools installed), in a Developer PowerShell so `cl` is on the path. Three `dz`
binaries, built one after another in the same checkout, so they share one `target` folder
(about 3 GB):

| Name | Ref | What its regions do with a large block |
|---|---|---|
| `v040` | tag `v0.4.0` | `malloc`, `free` when freed or when the region ends (master's regions are the same) |
| `keepfreed` | branch `reuse-region-blocks-keepfreed` | T-0471, and blocks freed while the region is open kept too |
| `t0471` | branch `reuse-region-blocks` | T-0471: kept when the region ends, if their size recurs |

1. `git fetch origin --tags`, then for each row, `t0471` last so the checkout ends on the
   branch that has the benchmarks: `git checkout v0.4.0` (or `git checkout -B <branch>
   origin/<branch>`), `cargo build --release -p dz`, and copy `target/release/dz.exe` to
   `C:/dz/<name>/dz.exe`.
2. From that checkout: `python tools/bench_frame_systems.py --cc cl --build
   v040=C:/dz/v040/dz.exe --build t0471=C:/dz/t0471/dz.exe --build
   keepfreed=C:/dz/keepfreed/dz.exe --markdown systems.md`, and `python
   tools/bench_frame_temps.py --cc cl --dz C:/dz/t0471/dz.exe --base-dz C:/dz/v040/dz.exe
   --markdown temps.md`. Add `clang` to `--cc` if `clang --version` answers.
3. With `$env:DZ_CC = "cl"` (the gate's `--cxx` names only the C++ compiler), `python
   tools/bench_regions.py --cxx cl --runs 5 --dz C:/dz/keepfreed/dz.exe`, and the same with
   `t0471`: the gate's peaks, which is what the variant costs.

What decides it is the variant's frame times and page faults against `t0471`'s, beside its
peak: on Linux 4% off the median frame for 46% more memory. Put the tables in this file, in
a section of their own beside the Linux one, give them to the user, and leave the choice to
them; nothing here is for master until they settle it. Then delete the branch
`reuse-region-blocks-keepfreed`, local and remote, whichever way it goes: if the variant is
taken, it is written again on `master` with its tests and snapshots, not merged.

## Where the code is

| What | Where |
|---|---|
| A block freed while its region is open: `free_large`; the admission rule, `recurs` on the variant's branch | `crates/dz_project/src/std/memory/scope_arena.dz` |
| The pool: `take_large`, `give_large`, `seen`, `remember` | `crates/dz_project/src/std/memory/scope_pool.dz` |
| The benchmark and its tool | `tests/bench_programs/frame_systems/`, `tools/bench_frame_systems.py` |
| The gate the peak is held to | `tools/bench_regions.py` (T-0117) |
