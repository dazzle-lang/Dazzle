---
id: T-0476
title: Should regions keep the arrays a growing HashMap frees? Memory for speed, measured on Windows
milestone: M22
status: done
kind: feature
area: memory
---

**Done (2026-12-08): regions on one stack per thread, merged to `master` on the user's word.**
What was built and why is below, every step measured; the proposal it led to is D-0156,
still open for the user's decisions on the targets without a stack and on a memory mode.
What landing it needs is a task each: T-0477 (the rules pinned by tests), T-0478 (the
stack's size, against many threads), T-0479 (the targets without a stack), T-0480 (Windows:
today's changes measured), T-0481 (the experiment's markers out, the log, the site).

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

## A budget tried, on Linux

The middle option, keeping freed blocks only while what the pool keeps is under a share of
the most the thread's regions have held in large blocks at once (counted when a region takes
a block and when it gives one back; when over, the smallest kept blocks make room or the new
one goes to the heap), was built at 25%, 50% and 100% (branch `keepfreed-cap`, local to the
Linux machine, not pushed) and measured the same day, clang, `frame_systems` 600 frames,
median of 7, and the gate's peaks with 3 runs:

| Build | Frame p50 | Frame p99 | Page faults | Peak | `astar` peak (heap 7.6 MiB) |
|---|---:|---:|---:|---:|---:|
| T-0471 | 7.18 ms | 42.5 ms | 355k | 18.1 MiB | 7.6 MiB |
| budget 25% | 6.62 ms | 41.5 ms | 68k | 23.1 MiB | 8.8 MiB |
| budget 50% | 7.16 ms | 43.2 ms | 380k | 23.8 MiB | 8.7 MiB |
| budget 100% | 7.11 ms | 43.4 ms | 347k | 25.5 MiB | 8.9 MiB |
| no budget (the variant) | 6.75 ms | 41.5 ms | 110k | 25.8 MiB | 9.8 MiB |

It is not a dial. The peak barely follows the budget, since the high-water mark it is a
share of counts a map's old and new arrays both, at the height of a spike, and `astar` fails
the gate at every setting; and the speed does not follow it either, 25% beating no budget and
50% and 100% losing to both, so which blocks are evicted matters more than how many bytes
are kept. A budget that works would have to choose blocks by the sizes that will be asked
for, not by bytes.

## The investigation: every scenario, and what other allocators do (2026-12-07)

Asked for by the user before any of the options above is built: more scenarios than the
small benchmarks, big programs with many calls and allocations per frame, no setting that
trades speed for memory, and the techniques there are besides TLSF.

**How.** Branch `prof` (local to the Linux machine, not pushed, commit 685ae3cd) has the
runtime write one line per event to the file `DZ_PROF` names: a region's first allocation,
each chunk it takes, each large block a region allocates, grows in place, moves or frees
(while open, or when it ends), each pool miss and eviction, and each large block of the
heap's. `tools/region_prof/` there has the trace script, four probe programs and
`sim.py`, which replays a trace's requests through a keeping policy: a program asks for the
same sizes whatever the policy, so one trace measures every policy without the noise of
timing on a busy machine. The replay agrees with the real build: it puts the variant's
`astar` 2.1 MiB above the heap, measured 2.2.

**The scenarios, traced** (one run each, clang, Linux):

| Program | Threads | Regions used | Large region blocks | What they are |
|---|---:|---:|---:|---|
| the roguelike, its window, eight games the autopilot plays, 50 s | 16 | 141,585 | 0 | 4 KiB of small values a region (p50), 16 KiB p99 |
| `roguelike_frames` | 1 | 561,815 | 5 | small values only |
| a probe of 5 million calls, each with a region | 1 | 5,000,001 | 0 | two chunks taken from the heap in all |
| `expr` | 1 | 74,774 | 22 | one tree's growth |
| `frame_systems` | 1 | 3,423 | 12,817 | maps and lists of 16 KiB to 4 MiB; 6,002 freed while their region is open |
| `astar` | 1 | 393 | 2,651 | 1,664 freed while open (map growth) |
| `frame_temps` | 1 | 501 | 1,000 | a list per frame, 16 KiB growing to 4 MiB |
| `words`, `generics` | 1 | 1, 13 | 24, 12 | one long build, nothing recurs |
| `json` | 1 | 2 | 4 | 120 MiB of small values in one region |
| `load_once` | 1 | 2 | 1 | one 128 MiB temporary, then 128 MiB on the heap |

So the big programs, the real game included, never reach the large-block path: their cost
is opening and closing regions, which the chunk pool already makes free. What T-0471 and
this task decide matters to frame systems that build maps and lists of tens of KiB to MiB, a
pathfinder or a flow field, and to one-off temporaries, where keeping is a risk.

**A problem older than T-0471, found on the way.** The chunk pool keeps every chunk a
region gave back, for the rest of the thread, and gives none to the heap. A probe that
parses two million small strings in a region and then builds as many on the heap
(`probes/parse_then_build`) peaks at **324 MiB with regions, on master as on T-0471, and
209 MiB on the heap**, 55% more, and runs 13% slower: the 128 MiB of chunks the parse took are
held while the heap grows. `json` has the same shape. The gate's programs never free small
values in one region and build on the heap after, so it has not seen this.

**What other allocators do** (two surveys, from the allocators' sources and papers):

* *Keep a fixed amount*: macOS libmalloc keeps 16 freed large blocks (a ring, best fit,
  refused if half would be wasted); Unreal's binned allocator up to 64 blocks or 64 MiB;
  snmalloc 2 MiB per thread; Zig's arena, bumpalo and Unity's TempJob keep the biggest they
  ever had, which Unity's documentation names as the bloat it causes after a burst.
* *Give back after a time*: jemalloc purges a freed page over 10 s along an S-curve;
  mimalloc after 10 ms to 1 s. A block needed again a few frames later is at the edge.
* *Follow demand* (the ones that need no setting): Go keeps 1.125 times the largest heap
  goal of its last 16 collections and gives the rest back; tcmalloc's Temeraire keeps the
  largest dip in usage of the last second or two, plus 10%, and halves the idle part after
  two seconds of no change; glibc raises its `mmap` threshold to the largest block freed, so
  same-sized blocks come back from its heap (why Linux gains little here); Unity's rewindable
  allocator keeps what the last cycle used.
* *Make kept memory fit more requests*: TLSF (Masmano et al., 2004) is an allocator, not a
  policy: free blocks in lists by two levels of size, a power of two and then a linear split
  of it, found in constant time with two bitmaps, and a freed block joined at once to free
  neighbours, so kept memory is one pool that a request of any size is carved from; it is
  what Vulkan Memory Allocator, D3D12MA and Unity's dynamic heap use. Buddy allocators and
  size classes (jemalloc's four per doubling) do the same more coarsely.
* *Avoid the old arrays*: reserve address space and commit as an array grows, so it never
  moves (Our Machinery, Fleury, Molecular Matters); grow a list in place when it is the last
  allocation; Go 1.24's maps split one table of at most 1024 slots at a time, so a map never
  allocates one big array.
* Windows: `malloc` above about 1 MiB is `VirtualAlloc` and `VirtualFree` each time (why
  T-0471 helped there and not here), the NT heap also decommits free runs over 4 KiB once
  64 KiB is free, and the Segment Heap moves the cliff down to 508 KiB.

**The policies replayed.** `heap` gives every block back; `t0471` is this branch;
`keepfreed` is T-0471 with blocks freed while open kept too; `window` keeps every freed
block, while open or at the end, only while what is live and kept together stays under
1.0625 times the most that was live at once in the last second, giving kept blocks back
first when a request misses, as Go and Temeraire do. Like T-0471 it keeps only sizes that
recur, hands a new allocation only a kept block at most 1.25 times its size, and hands a
growing one any kept block, so a list that starts at 16 KiB grows in last frame's 4 MiB block.
`ideal` is the window with kept memory as one pool any request is carved from, TLSF's best
case. Peak and demand count the large blocks only (live and kept), and *fresh* is the MiB of
blocks of 1 MiB or more newly taken from the C heap, which on Windows is what is faulted in:

| Program | Policy | Peak MiB | Heap calls | Fresh MiB |
|---|---|---:|---:|---:|
| `frame_systems` | heap | 12.8 | 22,026 | 6,389 |
| | t0471 | 12.8 | 10,753 | 3,986 |
| | keepfreed | 21.1 | 2,647 | 2,054 |
| | window | 13.6 | 1,873 | 889 |
| | ideal | 12.8 | 144 | 473 |
| `astar` | heap | 5.0 | 2,734 | 18 |
| | t0471 | 5.1 | 1,747 | 18 |
| | keepfreed | 7.1 | 189 | 17 |
| | window | 5.3 | 301 | 13 |
| `frame_temps` | heap / t0471 / keepfreed / window | 4.1 | 6,000 / 1,518 / 24 / 26 | 3,500 / 14 / 14 / 14 |
| a 24 KiB and a 4 MiB list each frame | heap / t0471 / keepfreed / window | 8.0 | 5,594 / 23 / 23 / 25 | 4,252 / 22 / 22 / 22 |
| `generics` | heap / t0471 / keepfreed / window | 14.6 / 14.6 / 21.5 / 14.6 | 60 / 60 / 24 / 29 | 68 / 68 / 42 / 44 |
| `words` | heap / t0471 / keepfreed / window | 30.2 / 30.2 / 32.4 / 30.8 | 34 / 34 / 27 / 32 | 52 |
| `load_once` | every one but the window without recurrence | 128.0 | 14 | 255 |

What the variants showed:

* The window is what bounds the peak: it holds the footprint to the recent peak of
  demand, which the heap's own peak is, so a burst that recurs stays kept and one that
  stops is given back after a second, with no setting. Without its fit rule it held 20
  MiB on `frame_systems`, as big kept blocks went to small requests; at most 1.25 times for a
  new allocation keeps it at demand. Without the 6% slack, a 16 KiB miss evicted the 4 MiB
  block that recurs on every frame (the two-list program went from 23 heap calls to 1,110).
* Recurrence is what keeps `load_once` at 128 MiB: the window counts the regions' demand,
  not the heap's, so without it the 128 MiB temporary stayed kept while the heap grew, and
  the peak was 256. Counting the heap's demand too did the same, at a cost on every
  `malloc`.
* `frame_systems`: 78% fewer fresh MiB than T-0471 (889 against 3,986) and 57% fewer than
  keepfreed, at a large-block peak 6% above the heap's where keepfreed's is 65% above.
* Window lengths of 0.25 to 4 s of traced time (about 0.1 to 1.3 s untraced) changed little
  past 1 s; 0.25 s kept too little.
* `ideal` does better again (473 fresh MiB, 144 heap calls on `frame_systems`, at the
  heap's peak): that is the gain left for kept memory that splits and joins, TLSF over
  memory the runtime reserves, which is a much larger piece of work.

**Where it points** (the user's to decide): one policy for everything a region gives
back, large blocks and chunks alike, that adapts by itself:

1. Keep what is freed, while a region is open or when it ends, if its size recurs.
2. Hold live plus kept under the most that was live at once in the last second, plus a
   sixteenth, giving kept blocks back, oldest first, when a request misses or the second
   passes.
3. Give a new allocation a kept block at most a quarter bigger than it, and a growing one any.

The chunk pool would come under the same rule, which ends the 324 MiB above.

**Predictable, not only fast** (the user, 2026-12-07: a garbage collector's pauses make
Java games uneven on small handhelds such as the RG35XX). Nothing here traces memory, and
there is no background thread, so the work is bounded and done where the code allocates or
a scope ends. Two things in the policy still need care. "The last second" reads the clock,
so a slow device and a fast one would keep different blocks for the same program; the window
should be a count of what the program did (the region ends or the misses since a size was
last asked for, as `SCOPE_CACHE_AGE` counts misses now), which the replay found
insensitive past a point. And giving kept blocks back should happen a block at a time, on
a miss, not as a sweep when the window passes. The one cost left that the runtime cannot
bound is the operating system's: a fresh block's page faults, which keeping blocks takes
away rather than adds. Judge the policy by p99 and the slowest frame, not only the median:
on Windows T-0471 raised p99 from 74.5 to 85.0 ms with `cl`, which is not explained yet. Not done yet:
building it in the runtime and measuring real frame times and faults on Linux and on the
user's Windows PC, the gate's peaks, and whether reading the clock on a miss costs
anything; and the chunk side, which the replay does not model.

## The window, built (2026-12-08)

A prototype, branch `window-pool` (local to the Linux machine, not pushed): `ScopePool`
keeps blocks freed while a region is open and when it ends, if their size recurs (within
twice or half), while what the thread's regions hold in large blocks and what it keeps stay
under the most the regions asked for at once over the last 256 to 512 large-block requests,
plus a sixteenth: counted, not timed, so a slow device keeps what a fast one does. A miss
gives back the blocks kept longest until the new one fits; a new block takes a kept one at
most a quarter bigger, a growing one any. Chunks are kept only when a chunk within a
quarter of their size came back before: within twice, as first written, each chunk of a
region that doubles passed for a recurrence of the one before.

`frame_systems`, Linux, 600 frames, median of 7, clang / gcc:

| Build | Frame p50 | Frame p99 | Page faults | Peak |
|---|---:|---:|---:|---:|
| heap | 7.02 / 5.25 ms | 42.9 / 33.5 ms | 327k | 17.8 MiB |
| T-0471 | 7.06 / 5.24 ms | 42.5 / 33.0 ms | 340k / 382k | 18.1 MiB |
| keepfreed | 6.72 / 4.95 ms | 41.5 / 32.0 ms | 106k / 111k | 25.9 MiB |
| window | 6.72 / 4.96 ms | 42.1 / 32.8 ms | 213k / 197k | 24.3 MiB |

Spike frames and quiet frames apart (`--each`), every build's p99 is within the others'
run-to-run spread on Linux.

**The peak is glibc's, not the pool's.** The pool's own count stays under its budget (13.6
MiB of large blocks, as the replay said), but glibc keeps the blocks the pool gives back in
its own free lists, so both hold them. With `MALLOC_MMAP_THRESHOLD_=131072`, which makes
glibc unmap large blocks when they are freed as Windows does above about 1 MiB, one run each:
heap 14.4 MiB, T-0471 15.2, window 15.3. On Windows the window should be near the heap's
peak as it stands; on Linux, the way to the same is for regions to take large blocks from
the system themselves (`mmap`, `VirtualAlloc`) rather than from `malloc`, so what the pool
gives back is given back, and a list can grow with `mremap` without a copy. Not built: the
user's call.

The gate (`bench_regions.py --cxx clang++ --runs 5`): every peak within 10% of the heap's
(`astar` 7.6 / 7.9 MiB, `words` 30.9 / 31.4, `expr` 86.5 / 87.1, `roguelike_frames` 2.6 /
2.9, `load_once` 125.3 / 125.5), `expr` 16% faster than the heap, `roguelike_frames` 0.9%
slower (within the 2%), the loop rule flat. The parse-then-build probe, release builds:
heap 0.309 s and 208 MiB, master and T-0471 0.235 s and 322 MiB, the window 0.237 s and
**208 MiB**. A probe of five million calls with a region each: 0.224 s, as T-0471.

With the chunk rule tightened, `frame_systems` (600 frames, clang) takes 62k page faults
under the window against the heap's 327k, at 23.3 MiB against 17.6.

## Windows, every frame (2026-12-08)

`tests/bench_programs/frame_systems/windows-each-2026-12-08.md` on `reuse-region-blocks`
(15 runs, `cl` and clang, measured twice): T-0471's p99 is inside v0.4.0's run-to-run range
for spike and quiet frames alike; the 85.0 ms of 2026-12-07 was the machine that day
(v0.4.0 was at 74.5 ms then, 63.5 now), and stalls of 100 to 286 ms fell on whichever build
was running. What the run shows besides: Windows takes five times Linux's page faults for
the same program (the heap 1.69 M against 327k), and each block kept is time saved.
`cl`, measurement 1: heap 11.53 ms median frame and 1.69 M faults, v0.4.0 11.22 and 1.57 M,
T-0471 10.74 and 1.11 M, keepfreed 10.32 and 0.54 M at 25.8 MiB against 19.4.

## The whole memory architecture, reopened (2026-12-08)

The user set aside D-0046 and every earlier call on allocators ("ok, use `malloc`" was a
starting point) and asked what the memory under the language should be: the C library's
heap, mimalloc, the system's pages, or something else. Measured on Linux (Ryzen 7 H 255,
clang and gcc, 3 to 5 runs):

**Regions on the system's pages** (`mmap`, `VirtualAlloc`; a large block reserves eight
times its size and commits as it grows, chunks and kept blocks are released to the system):
worse. `frame_systems` 404k faults against the window's 62k and the heap's 327k, peak 25.2
MiB, 8% slower than the window: 4,658 blocks mapped and unmapped in 600 frames. Doubling
the budget changed little (364k), so it is not the budget: the pool keeps blocks whole, and
a request whose size matches no kept block goes to the system, where under `malloc` it took
memory glibc had freed from any size. A pool of whole blocks cannot stand in for an
allocator that splits and joins; the system's pages pay only underneath one (code kept in
the scratch of the session, not on a branch).

**mimalloc**, preloaded (2.2.4, 3.7.2) and compiled in (3.7.2's `static.c`, branch
`alloc-compare`), against glibc, regions off (`heap`) and on (`window`), clang:

| Program | heap | heap+mi | window | window+mi | Peak heap / heap+mi / window / window+mi, MiB |
|---|---:|---:|---:|---:|---|
| `frame_systems` | 1 | 0.933 | 0.934 | 0.913 | 17.5 / 26.2 / 23.2 / 28.2 |
| `frame_temps` | 1 | 1.140 | 0.964 | 0.964 | 13.6 / 14.2 / 13.6 / 14.2 |
| `astar` | 1 | 0.940 | 0.967 | 0.941 | 13.6 / 14.2 / 13.6 / 14.2 |
| `words` | 1 | 0.944 | 0.988 | 0.942 | 31.3 / 46.2 / 30.8 / 46.2 |
| `expr` | 1 | 0.909 | 0.844 | 0.842 | 86.7 / 170.2 / 87.2 / 176.2 |
| `json` | 1 | 0.709 | 0.830 | 0.731 | 164.2 / 194.4 / 172.6 / 206.3 |
| `load_once` | 1 | 1.369 | 1.006 | 1.284 | 125.5 / 176.1 / 125.7 / 178.1 |
| parse then build | 1 | 0.564 | 0.756 | 0.535 | 208.6 / 192.2 / 208.6 / 224.2 |
| many calls | 1 | 0.773 | 0.642 | 0.644 | 13.7 everywhere |
| `ecs` parallel | 1 | 1.117 | 1.000 | 1.152 | 13.7 / 14.5 / 13.7 / 14.5 |

jemalloc and rpmalloc, preloaded, did no better (jemalloc 0.92 on `frame_systems` at 35–42
MiB; rpmalloc the slowest). mimalloc's peaks are proportional, not a few MiB: `expr` twice
the heap's, `load_once` +40%, `words` +48%.

**Much of mimalloc's gain on Linux is huge pages.** This machine's transparent huge pages
are `always`; mimalloc takes about 100 page faults a program, in 2 MiB pages. With
`MIMALLOC_ALLOW_THP=0`, `expr` is 0.171 s against glibc's 0.122 and `json` 0.198 against
0.183. Windows gives large pages only to a process holding `SeLockMemoryPrivilege`, which
games do not have by default, so Linux cannot say what mimalloc does on Windows. Purging
at once (`MIMALLOC_PURGE_DELAY=0`) brings `expr` to 119 MiB and `words` to 36 but makes
`frame_systems` 27% slower with 878k faults: the same keep-or-give-back question the window
answers, which mimalloc answers by a clock (a delay in milliseconds), and the user wants
counts, not clocks.

**Where it stands:** regions with the window get most of the region-shaped gain at the
heap's peak with any allocator under them; what is left is the heap's own speed for code
that allocates outside regions (`json`, parse then build), and that is where Windows'
heap, with five times the faults, is the open question. Branch `alloc-compare` measures it:
heap, window, and each with mimalloc, `cl`, about fifteen minutes.

## What Dazzle knows, replayed (2026-12-08)

The user: rather than adapt a generic allocator, design one for what Dazzle knows (where
memory is asked for and given back, and how long it lives). To measure the ceiling first,
branch `site-prof` (local) traces each region's site (where its block is) and each large
request's call site, and `tools/region_prof/site.py` replays every program through policies
that know them. Fresh is what the program takes from the system and faults in; peak counts
large blocks; the stack's own columns count chunks too.

| Program | heap fresh / peak | window | region site keeps its last opening | call site keeps its last block | one stack per thread: high-water / most live |
|---|---|---|---|---|---|
| `frame_systems` (200 frames) | 2,863 / 12.8 | 507 / 15.4 | 251 / 35.3 | 715 / 25.6 | **20.1 / 12.9** |
| `frame_temps` | 4,047 / 4.1 | 8.0 / 7.0 | 8.1 / 8.1 | 8.1 / 6.1 | 5.1 / 4.2 |
| `astar` | 178 / 5.0 | 62 / 5.3 | 111 / 7.8 | 144 / 7.4 | 7.4 / 5.3 |
| `words` | 55 / 30.2 | 54 / 30.7 | 55 / 55.4 | 55 / 44.0 | 37.0 / 30.3 |
| `expr` | 218 / 111.7 | 210 / 160.2 | 218 / 218.2 | 218 / 165.0 | 112.1 / 111.8 |
| `load_once` | 256 / 128 | 256 / 192 | 256 / 256 | 256 / 192 | **128.1 / 128.1** |
| `mixed_order` | 4,768 / 8.0 | 16 / 12.0 | 760 / 16.0 | 16 / 12.0 | 8.2 / 8.2 |
| parse then build | 128 / 64 | 128 / 96 | 128 / 128 | 128 / 96 | 255.8 / 192.0 |

MiB. "Ideal", an allocator that reuses any freed memory for any size, takes fresh only
the most ever live: 12.8 MiB on `frame_systems`.

* **Keeping by site loses to the window.** Each site holds its own last peak while it
  waits, so the sites' memory adds up (`frame_systems` 35 MiB) where the heap's peak is the
  most live at once. What separates every policy from ideal is reusing memory across sizes
  and sites, not knowing which site comes back.
* **What does reach ideal is that regions nest.** One bump stack per thread for everything
  regions hold (open: remember the top; a block: on top; end: back to where it was; a block
  growing on top grows where it is, one below moves to the top) has a high-water within a
  few percent of the most live at once in most programs, and takes it from the system once:
  `frame_systems` 20 MiB fresh against the heap's 2,863 and the window's 507; `load_once`
  128 MiB against 256, its list growing where it is with no copy; `expr` 112 against 218.
  Its chunks, pool, window, ghosts and fit rules all go away.
* **Where the stack falls short:** a block freed below the top is a hole until what is
  above it goes (`frame_systems` 2,181 times, high-water 20 against 12.9 live; reusing
  holes first-fit takes it to 20.1), and a block growing below the top moves (parse then
  build: a 64 MiB list grew under a later block, 256 against 192; `frame_temps` moved 1.5
  GiB, 0.5 with holes reused, about what `realloc` copies anyway).
* Open for the design: what a hole is filled by (TLSF over the stack's holes is one
  answer), whether a block that grows below the top should move to address space of its
  own and grow there by committing, when the stack's committed memory above its top goes
  back to the system (by counts), each thread's reservation, and targets without virtual
  memory.

## The region stack, built (2026-12-08)

Branch `region-stack` (local, a4e6977a): every region on a thread bumps into segments of
one reserved range (64 GiB of address space, committed a MiB at a time); the top segment
grows where it is, a region whose chunk is not on top starts a segment there, and a region
that ends marks its segments dead so the top comes down past them. Nothing is a large block
of its own, so a list that is the last allocation grows in place at any size. Each region
carries its site, set where it is declared; a region whose site has not ended one on this
thread before gives back what the stack committed above its top (first measured without
this, `load_once` kept its 128 MiB scratch while it built its world on the heap: 250 MiB).
The whole suite passes; `region_arena`'s check that nothing grows in place past 16 KiB is
reversed.

Linux, clang, median of 3 to 5 (gcc the same within a few percent):

| Program | Time: window / stack (heap 1) | Peak: heap / stack, MiB | Faults: heap / stack |
|---|---|---|---|
| `frame_systems` | 0.93 / **0.91** | 17.5 / 21.7 | 218k / 859 |
| `expr` | 0.85 / **0.76** | 85.7 / 89.7 | 6.7k / 120 |
| `json` | 0.82 / **0.70** | 164 / 187 | 36k / 515 |
| `words` | 0.99 / **0.93** | 31.4 / 39.7 | 4.7k / 93 |
| `generics` | 1.00 / **0.95** | 21.2 / 17.7 | 3.9k / 84 |
| `load_once` | 1.01 / **0.93** | 125 / 128 | 7.1k / 3.6k |
| parse then build | 0.75 / **0.74** | 209 / 244 | 75k / 40k |
| many calls | **0.65** / 0.71 | 13 everywhere | |

The rest within a few percent of the heap's time and peak; `ecs` 0.83 under the window
with clang, 0.96 under the stack. The faults are partly this machine's transparent huge
pages; on Windows, about one a 4 KiB page of the stack's high-water.

**Left:** a growing array that is not on top moves, and its old arrays stay as holes
until its region ends (`words` +26%, parse then build +17%, `json` +14% over the heap). A
candidate: a large growing array gets a range of address space of its own, grows there by
committing, and any range kept from before fits any array, since all are huge. And for
servers (the user, 2026-12-08: big data on a VPS, where memory matters more than a little
speed): a recurring scope keeps the most it ever used, per thread, so one huge request
stays held by its worker for the rest of the run; the proposal is to keep the most of a
scope's last few openings and hold committed memory above the top to a share of what is
in use, measured on a server-shaped benchmark before deciding whether a size profile is
needed at all.

## Retention, slots and a server, built (2026-12-08)

Three changes on `region-stack`, each measured alone. None made any program worse; one
other attempt did, and was taken back out:

- **Decay.** The stack keeps committed what the most a recurring site reached, until that
  site ends 16 times in a row under seven eighths of it; the peak then comes down to what
  it reached last and the rest goes back. Counted in endings, not timed. A frame whose
  spike comes at least every 16 frames keeps its memory; a server's worker gives a big
  request's back after a few ordinary ones (60 MiB held to the end before, 16 now).
- **Slots.** 64 ranges of 1 GiB of address space a thread, reserved together. An array of
  64 KiB or more that must move to grow, because something was built after it, moves to a
  slot and grows there by committing, without moving again. A slot given back keeps its
  pages for the next array, best fit by pages; the stack's trims give them back to the
  system. Parse then build 244 → 212 MiB, `json` 187 → 171. Slots for *every* big block,
  moved or not, made `frame_systems` 45 MiB and `astar` 23.6: taken out.
- **Holes reused.** A new block of 16 KiB or more takes a hole a moved array left in its
  region, by size class (48 classes, from 32 before), before bumping. Small gains on
  `words`, `expr` and `frame_systems`, no losses.

Linux, clang, median of 5, against the heap (`tools/bench_memory.py`):

| Program | Time | Peak: heap → stack, MiB | Faults: heap → stack |
|---|---|---|---|
| `frame_systems` | 0.92 | 17.7 → 22.7 | 172k → 880 |
| `expr` | 0.76 | 86.4 → 87.7 | 6.6k → 118 |
| `json` | 0.68 | 164.6 → 171.3 | 36k → 507 |
| `words` | 0.94 | 30.9 → 37.7 | 5.1k → 93 |
| `generics` | 0.95 | 21.2 → 17.7 | 3.9k → 86 |
| `load_once` | 0.94 | 125 → 127.7 | 6.9k → 3.6k |
| parse then build | 0.70 | 209 → 212 | |

Against Rust's halves (the stack is faster on all of them): `words` 36.1 (Rust) against 37.7;
`expr` 82.8 against 87.7; `json` 194.1 against 171.3; `generics` 21.9 against 17.7. The small
programs' peaks (`astar`, `raytrace`, `nbody`, `ecs`) read 12.8–12.9 MiB for both, which
was the Python runner's own memory, not theirs: a process started from Python reports at
least the interpreter's peak until it calls exec. `tools/bench_memory.py` reads peaks through
`tests/bench_programs/measure.cpp` since, for that reason.

**The server** (`tests/bench_programs/server`, `tools/bench_server.py`): four workers
handling 10,000 requests each, the 2,000th of each fifty times the usual size. MiB:

| Build | Peak | Held after the big requests |
|---|---|---|
| heap | 33–36 | 17–21 |
| stack, before decay | 60 | 59.8 |
| stack | 38–40 | 16 |
| window | 24–27 | 8–9 |
| Rust | 22–26 | 12.8 |

**What is left is a trade, not a fix.** How much a scope's memory is kept after it ends:
kept, the next opening faults nothing; given back, the footprint is lower and a recurrence
faults again. Every allocator has this dial (glibc's trim threshold, mimalloc's purge delay,
Go's scavenger); the decay rule is a middle setting, and a memory-over-speed mode would be
this dial at "keep nothing past a scope's end". What else could gain: holes reused by a free
list that splits and joins, not by size class (`frame_systems` is 21 MiB against the
replay's ideal 12.8), and the server's peak, not yet traced. Whether the stack is right
for Dazzle is decided on Windows, where a fault costs about five times Linux's.

Measured on Windows since: `tests/bench_programs/frame_systems/windows-stack-2026-12-08.md`,
and the design written up for the user as D-0156.

## Tightening the stack's memory (2026-12-08, afternoon)

First, a correction: Linux peaks read by a tool that starts each program from Python
include the interpreter's ~18 MiB until the program calls exec, so every small program read
the same; `tools/bench_memory.py` reads them through `tests/bench_programs/measure.cpp` now.
Read properly, the stack against 0.4 on Linux (clang, median of 7): faster on every program
but `nbody` (level), level or better on the big programs' peaks (parse then build 324 →
212 MiB), but small programs larger: `nbody` 2.3 → 6.1 MiB, `astar` 8.0 → 11.5, `ecs` 1.9
→ 3.6.

Diagnosed with counters in the pool (a patch, not kept): no stack fragmentation at all, in
any program (no dead segment ever sat under the top). Two causes instead:

- **Transparent huge pages.** This box has them on for every mapping, and a stack's first
  touch took a 2 MiB page. With them off for the process alone (`prctl`), the stack's
  small programs match the heap's (`nbody` 2.2 against 2.3, `ecs` 1.8 against 1.8). But
  they are worth much to the big ones: `json` 0.131 s with them, 0.193 without; `expr` 0.092
  against 0.122. Part of the stack's speed on Linux is that it is one mapping the kernel
  backs with huge pages. **Kept (fd86bc2b):** the first 4 MiB of each reservation in small
  pages, huge pages past them. `nbody` 2.3, `ecs` 1.7, `astar` 9.7, `frame_systems` 21.4,
  the server 12.3 MiB held after its big requests (16.0 before; Rust 13.0); times the
  same. With 2 MiB instead, `frame_systems` was back at 22.8.
- **Holes from tables that double.** A map's new table is taken before its old one is
  freed, so `realloc` and the slots never see it, and no doubled table fits in the holes
  the ones before it left: `words` freed a chain from 16 bytes to 4 MiB, about 8 MiB.
  **Kept:** a freed block of 256 KiB or more in a region whose site has not ended before
  gives its whole pages to the system (`madvise(MADV_DONTNEED)`; `DiscardVirtualMemory` on
  Windows, which leaves them committed) and stays a hole. `words` 37.6 → 31.3 MiB, the
  heap's; nothing else moved. A recurring region keeps its holes, since its next opening
  bumps through the same pages: `astar`'s holes are of that kind (64 KiB to 1 MiB).
  Discarding from 64 KiB instead of 256 changed nothing.
- **The margin kept above the top.** A trim kept a MiB past the top, on every thread.
  **Kept:** 64 KiB. The server's workers hold 6.1 MiB after their big requests, where they
  held 12.3 (Rust 13.0); same time; the rest the same, `astar` 2,000 faults more (under 1%
  of its time even at Windows' cost of a fault).

**What a fault costs, and what a memory-over-speed setting would buy.** A build that gives
back everything at every region's end (the stack above the top, every free slot's pages,
every big hole, recurring or not; `giveall.patch`, not kept) brings `frame_systems`' faults
back, 5 thousand to 307 thousand, and its time back to the heap's: 3.91 s to 4.28 (heap
4.25), 17.2 MiB (heap 17.6, stack 21.2). On this machine the stack's whole gain on that
program is faults avoided, about 1.2 µs each. The server under it is 45% slower (2.43 s to
3.51, the heap 2.93, Rust 3.46) for a peak of 25.5 MiB (the default's 31–37, run to run,
like the heap's; Rust 25.5) and 10.1 MiB held after (the default's 6.1 since the margin
above). Its slots, given back at every request's end, are fetched again by the next:
without that trim the server was fast but held 32.8 MiB; keeping a MiB per free slot was
3.13 s and 17.8 MiB, worse than the default on both. So a memory-over-speed setting buys
only a server's peak, at nearly half its speed; the default's decay already holds less
than Rust after a burst.

**What is left between the stack and the heap, by kind:**

- Kept across openings, by design: `frame_systems` 21.2 against 17.6 MiB, its spike every
  three or four frames, which is what saves its faults; `astar` 1.3 of its 1.9 MiB.
- Small blocks freed inside one opening: `json`'s region frees 680 thousand blocks of 32 to
  512 bytes, reused only by a `realloc` of their size, so that a new allocation stays one
  pointer bump; the heap reuses them for anything. `json` 171 against 164 MiB (4%), `expr`
  87.4 against 86.6, on programs the stack runs 22–30% faster. Reusing them would put a
  test on the bump's path.
- `json` on Windows, 7% slower than 0.4 (0.314 s against 0.294): not reproduced on Linux,
  where with huge pages off for the process the heap, 0.4 and the stack all run it in
  0.19 s. With them on, both 0.4 and the stack gain, the stack more. Open, for Windows.

## Predicting a list's size per site: measured, not built (2026-12-08)

A `List`'s growth reaches the allocator with the `#location` of the `push` that grew it, so
the allocator could learn, per site, how large that site's lists end up and allocate that
at once, saving the moves. Whether there is anything to save was counted first: each
`realloc` that moved a block, by the size it moved to and the bytes copied (a diagnostic
build, reverted).

| Program | Moves | Copied | Grown in place | First allocations |
|---|---:|---:|---:|---:|
| `json` | 226 thousand, 128–512 B | 31 MiB | 165 thousand | 426 thousand |
| `frame_systems` (600 frames) | 24 thousand, 32 B–64 KiB | 38 MiB | 20 thousand | 4 thousand |
| `astar` | 2 thousand | 4 MiB | 1.4 thousand | 394 |
| `parse_then_build` | 10 | 64 KiB | 1.7 million | 2 |
| `words`, `expr` | none | | | |

Only `json` moves much: an array is allocated, its first element (an object, with lists of
its own) is built above it, and the array must move to grow. `perf` puts the whole
allocator at about 8.5% of `json`'s time (`realloc` 3.1%, `free` 2.5%, `resize_in_place`
1.8%, the vtable calls 1.2%) and the copying at most a share of `memmove`'s 6%; the moves are
a quarter of the `realloc` calls. A perfect prediction would save `json` about 3–4% and
nothing elsewhere: `frame_systems`' 38 MiB copied over 600 frames is about 4 ms of 3.9 s.
Against that, a prediction can only be learnt where a list grows, never where it ends
(its drop has no location), so it can only learn upward, and over-sizing `json`'s short
lists is what cost 100 MiB when every list started at 8 (T-0173). So it is not built.

## Threads that come and go, and two smaller things (2026-12-08, late afternoon)

**A short thread paid for its reservations.** A thread reserves its stack (and its slots,
if it uses them) as it opens its first region and releases them as it ends. A program that
starts 20,000 threads one after another, each building a list of 1,000 numbers, ran 1.6 s
on the stack against 0.4's 0.86 s, with two page faults a thread: about 35 µs a thread, more
than the thread itself. Most of it was giving pages back over the whole 64 GiB range at the
end; the rest, reserving and releasing it. Now the runtime keeps up to four released
reservations for the next ones of their size (`dz_native_pages_release`), and the pool
gives back the pages it committed before it releases, all but the stack's first
`SCOPE_MARGIN`, which the next thread's first region uses without faulting: 0.90 s, the
faults gone, every other benchmark unchanged. What is kept: four ranges of address space
and 64 KiB of memory each, at most. `foreign_thread_regions` still holds: 200 threads one
after another keep less than one thread's of either.

**The thread's pool is read only when a block is not in the region's chunk.** `free`,
`realloc` and `resize_in_place` asked whether a block was in a slot, a read of the
thread-local pool, before whether it was in the region's current chunk, which nearly every
block is. Now the chunk first. The same speed on Linux, where a thread-local is one load;
on Windows it is three dependent loads, and `json`, 7% slower than 0.4 there, frees and
grows 1.4 million blocks: measured there with the rest.

**Populating a commit at once, measured and set aside.** Asking Linux to map a fresh MiB of
the stack in one call (`MADV_POPULATE_WRITE`) instead of a fault a page: no faster with
huge pages on or off, and 30–40 MiB more peak, since a commit is mapped whole whether it is
used or not. Windows has no cheaper way either: a page fault is what committing costs.

**Valgrind cannot run the stack.** It caps a process's address space, and the 64 GiB
reservation fails: `panic: out of address space reserving the region stack`. The fallback
D-0156 asks for, chunks from the heap when the reservation fails, is what lets it run.

## Where a stack cannot be reserved (2026-12-08, evening)

Built: a thread whose reservation fails remembers it (`ScopePool::has_stack`) and its
regions take chunks from the heap, which go to the pool's list as they end (`take`, `give`,
what regions did before the stack). Three ways a reservation fails, each panicking before:

- **A capped address space**, `ulimit -v`, or a 32-bit process: `json` under a 4 GiB cap ran
  in the same time on heap chunks. `regions_run_without_their_stack` (Linux) runs eight
  region-heavy programs of `tests/run` under that cap and expects what they print uncapped.
- **Valgrind**, which caps it: `callgrind` now runs `json` (1.73 billion instructions), so
  instruction counts, steady on a busy machine, are there for the stack too.
- **More threads alive at once than 128 TiB holds stacks**: 3,000 threads, each holding a
  list in a region while all the others start, panicked at about the 2,000th. Now the
  rest run on heap chunks. So the stack's size bounds no program, only how many threads
  are fast; whether 64 GiB is the right size is still to measure.

What the fallback costs, the same binaries with the address space capped at 4 GiB and not,
Linux, median of 7:

| | stack | heap chunks |
|---|---|---|
| `json` | 0.131 s / 171 MiB | 0.138 s / 181 MiB |
| `expr` | 0.093 / 87.4 | 0.106 / 116.5 |
| `words` | 0.120 / 31.4 | 0.123 / 36.2 |
| `astar` | 0.302 / 9.8 | 0.301 / 13.8 |
| `frame_temps` | 0.226 / 5.6 | 0.264 / 15.0 |
| `frame_systems` | 3.89 / 21.2 | 3.94 / 27.6 |
| `parse_then_build` | 0.227 / 210 | 0.255 / 209 |

Up to 17% slower and up to 2.7 times the memory where regions recur: the pool keeps a
chunk for each size that came back, not one range used from the bottom up. A fallback, not
a mode to choose.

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
| The region stack: `push_segment`, `extend`, `drop_segment`; retention, `ended`, `trim_stack`; slots, `take_slot`, `grow_slot`, `give_slot`; the fallback, `has_stack`; a thread's end, `Drop` | `crates/dz_project/src/std/memory/scope_pool.dz` |
| A region on the stack: `grow_on_stack`, `in_chunk`, `alloc_slot`, `free_slot`, `discard`, `release` | `crates/dz_project/src/std/memory/scope_arena.dz` |
| A region's site, set where it is declared | `open_region` in `crates/dz_c/src/lower.rs` |
| The pages natives (`VirtualAlloc` on Windows, `mmap` elsewhere) and the reservations kept for the next thread | `crates/dz_c/src/runtime.rs` |
| Every program's time, peak and faults by build; the server over time | `tools/bench_memory.py`, `tools/bench_server.py`, `tests/bench_programs/server/`, `tests/bench_programs/short_threads/` |
| The tests: a foreign thread's stack goes, a capped address space falls back | `tests/run/foreign_thread_regions/`, `regions_run_without_their_stack` in `crates/dz/tests/run.rs` |
