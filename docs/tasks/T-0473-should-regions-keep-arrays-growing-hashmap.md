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

## Measured on Windows

The user's i7-7700 (Intel64 Family 6 Model 158, 8 threads, 24 GB), Windows 10 19045,
2026-12-07, by the steps below: `cl` 19.51.36257 (Visual Studio 18) and clang 21.1.8, both
targeting MSVC. The three `dz` binaries were built from `v0.4.0` (7956ebce),
`reuse-region-blocks-keepfreed` (dc93d5cc) and `reuse-region-blocks` (a76ec418). The
Windows tools count no large `malloc`s, so that column of the Linux table has no match here.

**`frame_systems`**, 600 frames, median of 7 runs, alternating; peak is the largest of any
run; `heap` is `v040` with `DZ_REGIONS=0`:

| Compiler | Build | Frame p50 | Frame p99 | Slowest frame | Run | Peak | Page faults |
|---|---|---:|---:|---:|---:|---:|---:|
| cl | heap | 12.77 ms | 77.79 ms | 120.02 ms | 14.155 s | 19.8 MiB | 1,676,599 |
| cl | v040 | 12.10 ms | 74.52 ms | 109.12 ms | 13.841 s | 19.4 MiB | 1,570,390 |
| cl | t0471 | 11.86 ms | 85.04 ms | 108.31 ms | 13.970 s | 19.4 MiB | 1,106,507 |
| cl | keepfreed | 11.47 ms | 74.68 ms | 98.27 ms | 13.144 s | 25.7 MiB | 543,373 |
| clang | heap | 11.84 ms | 71.80 ms | 96.35 ms | 13.030 s | 19.8 MiB | 1,672,722 |
| clang | v040 | 10.97 ms | 64.79 ms | 81.99 ms | 12.356 s | 19.3 MiB | 1,570,664 |
| clang | t0471 | 10.82 ms | 71.35 ms | 95.82 ms | 12.323 s | 19.4 MiB | 1,106,520 |
| clang | keepfreed | 10.35 ms | 62.41 ms | 90.72 ms | 11.753 s | 25.7 MiB | 543,348 |

The variant against `t0471`: the median frame 3.3% shorter with `cl` and 4.3% with clang,
p99 12% shorter with both, the whole run 5.9% and 4.6% shorter, and 51% of the page faults
gone (1.11 million to 543 thousand). Its peak is 32% above `t0471`'s (19.4 to 25.7 MiB) and
30% above the heap's. `t0471` against `v040`: the median frame 2.0% and 1.4% shorter, 30% of
the page faults gone, the same peak, and p99 longer with both compilers (74.5 to 85.0 ms
with `cl`, 64.8 to 71.4 ms with clang). Page faults are three to five times Linux's for every build
(1.1 million for `t0471` here, 355 thousand there; 543 and 111 thousand for the variant).

**`frame_temps`**, 500 frames, median and fastest of 10 runs; `regions before` is `v040`,
`regions` is `t0471`:

| Compiler | Build | Lists | Per frame (median) | Per frame (fastest) | Peak |
|---|---|---|---:|---:|---:|
| cl | heap | fresh | 3.157 ms | 3.012 ms | 10.0 MiB |
| cl | heap | reuse | 1.072 ms | 1.035 ms | 10.0 MiB |
| cl | regions before | fresh | 3.095 ms | 3.008 ms | 10.0 MiB |
| cl | regions before | reuse | 1.049 ms | 1.033 ms | 10.0 MiB |
| cl | regions | fresh | 1.033 ms | 1.005 ms | 10.0 MiB |
| cl | regions | reuse | 1.122 ms | 1.013 ms | 10.0 MiB |
| clang | heap | fresh | 2.893 ms | 2.771 ms | 9.9 MiB |
| clang | heap | reuse | 0.784 ms | 0.758 ms | 10.0 MiB |
| clang | regions before | fresh | 2.864 ms | 2.813 ms | 10.0 MiB |
| clang | regions before | reuse | 0.781 ms | 0.751 ms | 10.0 MiB |
| clang | regions | fresh | 0.773 ms | 0.741 ms | 10.0 MiB |
| clang | regions | reuse | 0.764 ms | 0.752 ms | 10.0 MiB |

T-0471 takes `fresh` from 3.10 to 1.03 ms with `cl` and from 2.86 to 0.77 ms with clang, to
what `reuse` costs, at the same peak.

**The gate** (`bench_regions.py --runs 5`, `DZ_CC` set to the compiler), run time against
the heap's and peak, for both builds:

| Program | Compiler | Peak, heap | Peak, `t0471` | Peak, keepfreed | Time / heap, `t0471` | Time / heap, keepfreed | Peak within 10%, `t0471` / keepfreed |
|---|---|---:|---:|---:|---:|---:|---|
| astar | cl | 10.4 MiB | 10.2 MiB | 12.3 MiB | 1.019 | 0.928 | yes / **no** |
| astar | clang | 10.4 MiB | 10.2 MiB | 12.3 MiB | 0.983 | 0.856 | yes / **no** |
| words | cl | 32.7 MiB | 32.7 MiB | 34.5 MiB | 0.971 | 1.100 | yes / yes |
| words | clang | 32.7 MiB | 32.7 MiB | 34.5 MiB | 1.003 | 0.997 | yes / yes |
| expr | cl | 110.6 MiB | 110.5 MiB | 110.6 MiB | 0.737 | 0.733 | yes / yes |
| expr | clang | 110.6 MiB | 110.6 MiB | 110.6 MiB | 0.655 | 0.677 | yes / yes |
| roguelike_frames | cl | 6.1 MiB | 6.0 MiB | 6.2 MiB | 0.977 | 1.012 | yes / yes |
| roguelike_frames | clang | 6.0–6.1 MiB | 6.1 MiB | 6.1 MiB | 0.988 | 0.939 | yes / yes |
| load_once | cl | 133.9 MiB | 134.0 MiB | 134.0 MiB | 0.975 | 1.016 | yes / yes |
| load_once | clang | 133.9–134.0 MiB | 134.0 MiB | 134.0 MiB | 1.007 | 0.956 | yes / yes |

The loop rule is flat for both builds with both compilers (5.7–5.8 MiB at ten thousand
passes, 5.3 MiB at a million). The heap columns come from two separate runs, so a program's
heap time differs between them; each ratio is against its own run's heap. `words` with `cl`
at 1.100 was one run of five: run again alone with ten, it was 0.951 for the variant and
0.969 for `t0471`, at the same peaks.

What the gate refuses is `astar`'s peak, 18% above the heap's with both compilers (10.4 to
12.3 MiB; 29% on Linux), and nothing else: `words` is 5.5% above, `roguelike_frames` within
2% (16% on Linux). On `astar` the variant also runs 7% (`cl`) and 14% (clang) faster than
the heap, where `t0471` is within 2% of it.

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
