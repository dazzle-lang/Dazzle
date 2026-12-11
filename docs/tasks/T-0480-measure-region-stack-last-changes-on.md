---
id: T-0480
title: Measure the region stack's last changes on Windows
milestone: M22
status: done
kind: feature
area: memory
---

The region stack was measured on Windows (i7-7700, `cl`) on 2026-12-08 morning
(`tests/bench_programs/frame_systems/windows-stack-2026-12-08.md`). Seven changes since were
measured on Linux only (T-0476):

1. a reservation's first 4 MiB in small pages (no effect on Windows expected);
2. a one-off region's big holes give their pages back, with `DiscardVirtualMemory`;
3. a trim keeps 64 KiB above the top, not a MiB;
4. a thread's reservations kept for the next thread (`dz_native_pages_release`, an
   `SRWLOCK`), and the pool giving back only what it committed;
5. `free` and `realloc` reading the thread-local pool only off the region's chunk;
6. the heap-chunk fallback when a reservation fails;
7. a stack of 16 GiB, from 64, and 8 slots a thread, from 64; a full stack falls back to
   heap chunks (T-0478; reserving cost the same at every size on Linux, so check that on
   Windows with `short_threads`).

None has been compiled with `cl` yet (CI's msvc row compiles it once on `master`). What to
run on the user's Windows machine, about 15 minutes in all (the user's limit):

- `python tools/bench_memory.py --cc cl --build v040=<0.4's dz.exe> --build stack=target/release/dz.exe`,
  which now includes `short_threads` (20,000 threads one after another; on Linux the stack
  went from 2.37 to 1.07 times the heap's time with change 4).
- `python tools/bench_server.py --cc cl` with the same builds, for the held memory after a
  burst (change 3: 12.3 to 6.1 MiB on Linux).
- `python tools/bench_frame_systems.py` with the same builds, frame p50 / p99.

Open from the morning's run and to settle with this one: `json` was 7% slower than 0.4 on
Windows (0.314 s against 0.294), not reproduced on Linux; change 5 removes three dependent
loads from each of its 1.4 million frees and grows, which may be the difference. If it is
still slower, profile it with the Visual Studio profiler or `xperf` before guessing.

What instructions say (Linux, callgrind, 2026-12-08, the stack at T-0478 against 0.4): `json`
runs 1.718 billion against 1.706, 0.7% more. `realloc` no longer inlines `resize_in_place`,
which costs 14.9 million as a call of its own while `realloc` itself costs 4.0 million less;
`free` costs 2.8 million more (the region's chunk tested first, then the slots); malloc's
own work, 2.1 million, is gone. So 7% on Windows is not instructions on the path both share:
look at what Windows does differently, its `_Thread_local` loads (whether `free` and
`realloc` still reach `in_slots` for `json`'s blocks), its page faults (the run's
`PageFaultCount` against 0.4's), and the cost of a commit, before the code.

What is known of Windows' costs, from reading (2026-12-08, sources named): a
`cl` executable reads a `_Thread_local` with three dependent loads (`gs:[0x58]`, the
module's slot, the variable) and a fourth for `_tls_index`, where Linux takes one; `cl
/GA`, for executables only, drops the index load, so a build of an executable might pass it
(measure it with `json`). A first touch of a committed page costs about 0.7–1 µs (Bruce
Dawson, randomascii, 2014, on Windows 7; none published for 10 or 11), with the zeroing of
freed pages paid again in the System process, so the faults the stack saves are worth more
than they look in a process's own time. Nothing makes committed private memory resident in
one call but `VirtualLock`, capped by the working-set minimum; large pages need a
privilege and cannot be committed into a reservation, so neither fits the stack.

Record the numbers in a new `windows-stack-<date>.md` beside the first and in D-0156's
Windows table.

## Measured, 2026-12-08 evening

On the i7-7700 with `cl` 19.51: `master` at bfca0e4e (`now`) against `v0.4.0`, by the three
tools above, with `tests/run/region_stack` and `tests/run/foreign_thread_regions` run first.
Both print their `expected.txt`. The numbers, the commands, the two tests' stderr and json's
profile are in `tests/bench_programs/frame_systems/windows-stack-2026-12-08-evening.md`.
D-0156's Windows table is not updated here: the user is updating D-0156 on the other
machine.

Every change compiles with `cl` and runs. Against v040:

- **`frame_systems`:** frame p50 9.36 against 11.07 ms, p99 57.3 against 62.8 ms, page faults
  14 thousand against 1.57 million, peak 23.5 against 19.4 MiB.
- **The server after its burst (change 3):** it holds 7.8 MiB against 19.1, where the
  morning's `stack` held 14.1. Rust holds 6.3 MiB.
- **`words`' peak** is the heap's again (32.7 MiB, from 39.5).

Still open:

- **`json` is 10% slower than v040** (14% on 2026-12-09; now T-0509, which carries what
  follows) (0.334 s against 0.304), from 7% this morning, so
  change 5 did not close it. Profiled (Visual Studio's collector, decoded by `xperf`), the
  difference is in parsing, not in `realloc`'s own path:
  - **Kernel time:** 13–19 ms more per run (`ntoskrnl.exe`: 60.8 against 41.8 ms of 329
    against 314), with fewer page faults (43.7 thousand against 60.2 thousand).
  - **`take_spare`:** +7.2 ms.
  - **`json_Parser__object__o`:** +7.9 ms.
  - **`memmove`:** +4.3 ms.
  - **Partly offset** by v040's heap calls in `ntdll.dll` and the CRT (−8.1 ms and more).

  With Microsoft's public symbols, the kernel time is page faults (`KiPageFault`: 11.4% of
  the run against 7.9%). Most of them are in `json_Parser__object__o` writing into arrays as
  they grow. `now` also spends time giving pages back:
  - `DiscardVirtualMemory` from `ScopeArena::discard`, which gives every freed large block's
    pages back in a region that does not recur, as `json`'s does not: 2.5%.
  - `VirtualFree` when the region ends: 2.3%.

  A discarded page stays committed, so its next write faults in a zeroed page. `now`'s
  faults are fewer than v040's but cost about twice as much each (about 1.0 µs against 0.44).
  v040 pays `HeapReAlloc` and `HeapFree` instead (13%). The details are under "The kernel's
  part" in the evening file. Whether to change change 2 for a block a region reuses at once
  is the user's call.
- **`short_threads`:** 1.16 times v040's time (2.794 s against 2.416), 1.15 times the heap's.
  On Linux it is 1.07.
- **`words`, `parse_then_build` and `nbody`:** 5%, 6% and 7% slower than v040. `nbody`
  barely allocates, so its 7% is not region memory.

## The commits up to b6cb22b9, 2026-12-11

`python tools/bench_ab.py --base c17192dc` on another Windows machine (i5-13500, clang 21.1),
over T-0544 to T-0559, including T-0547, T-0550, T-0551 and T-0556: the whole suite within
noise but for `ecs_frames`' buffered form, which T-0550 made 6% faster and 1.3 MiB higher at
its peak (its task has the table).

## Thresholds only Windows can judge (T-0554, 2026-12-10)

T-0554 changed each of the region allocator's thresholds in turn on Linux. These moved
nothing there, since committing is free on Linux or the suite does not take their path, and
were set by a measurement on Windows that nothing repeats. Run each with `tools/bench_ab.py`,
the threshold changed in the head's build, and record the result in `docs/memory.md` section
12:

- `SCOPE_COMMIT` (1 MiB), `SCOPE_MARGIN` (64 KiB): T-0517's `short_threads`.
- `SCOPE_SLOT_STEP` (64 KiB) and `grow_slot`'s quarter: T-0522's ECS, `ecs_frames` with its
  world in a region (`kept alone`).
- `SCOPE_SPARE_WALK` (8): T-0522. At 1 it moved nothing on Linux; if it moves nothing here
  either, the walk in `take_big_spare` goes, and `SCOPE_SPARE_UP` stays (`words`).
- `SHARED_NEW_SPARE` (2), `SHARED_GROW_SPARE` (4): T-0539's langbench ECS.
- The shared region against an ordinary one: `python tools/bench_ecs_frames.py`, `lent` against
  `buffered`. Equal on Linux, so T-0541 was closed with no change (D-0163); if `lent` costs
  more here, it reopens, with D-0163's option D first.

## Done, 2026-12-11

On the i5-13500 (Windows 11 26100, clang 21.1, `--release`), at b995f73c. Each threshold was
set to about a quarter and four times its value in a `dz` of its own, std edited, built and
restored, and run through `tools/bench_ab.py` against the same `dz` unchanged (7 runs a
side, 9 to 11 for reruns). The results are in `docs/memory.md` section 12's rows:

- **`SCOPE_COMMIT`** (256 KiB, 4 MiB) and **`SCOPE_MARGIN`** (16, 256 KiB), on
  `short_threads`, `frame_temps`, `json`, `expr`, `frame_systems`: nothing past 3%, the same
  peak and faults. T-0517's gap was the whole MiB committed at once, and its fix commits
  doubling from the margin, so neither size reaches a small thread.
- **`SCOPE_SLOT_STEP`** (16, 256 KiB) and **`SCOPE_SLOT_GROWTH`** (1, 16), on `ecs_frames`'
  six forms: nothing. The default form's peak reads 13.8 or 14.3 MiB from one run to the
  next with the same `dz`, so the gate marks it now and then either way.
- **`SCOPE_SPARE_WALK`**: at 64, nothing in the whole suite. At 1, `short_threads` 1.17x and
  `frame_systems` 1.07x slower, then 1.04x and 1.04x over 11 runs, no memory or faults
  moving. Probably noise or layout, but not shown free, so the walk stays.
- **`SHARED_GROW_SPARE`**, on the langbench ECS (10 runs, round-robin):

  | `SHARED_GROW_SPARE` | serial | peak commit | parallel | peak commit |
  |---|---:|---:|---:|---:|
  | 2 | 0.468 s (1.10x) | 37.7 MiB | 0.432 s | 34.7 MiB |
  | 4 (as is) | 0.425 s | 40.7 MiB | 0.429 s | 34.8 MiB |
  | 64 | 0.417 s | 45.6 MiB | 0.433 s | 34.8 MiB |

  T-0539's table again: 4 stays. **`SHARED_NEW_SPARE`** at 1 or 8 moves nothing there or in
  `ecs_frames`.
- **`lent` against `buffered`** (`bench_ecs_frames.py --cc clang`, a frame's median of 10):

  | Build | lent fresh | lent kept | buffered fresh | buffered kept | alone fresh | alone kept |
  |---|---:|---:|---:|---:|---:|---:|
  | regions | 1.089 ms | 1.079 | 1.356 | 1.031 | 1.087 | 1.099 |
  | heap | 1.292 | 1.088 | 1.317 | 1.065 | 1.342 | 1.119 |

  The shared region costs nothing against an ordinary one running the same systems: `lent`
  against `alone`, 1.089 against 1.087 fresh and 1.079 against 1.099 kept. Against
  `buffered`, kept `lent` is 4.7% slower with regions and 2.2% on the heap, where no region is
  shared; the forms differ (lent runs its systems in a `parallel` block, buffered applies a
  command buffer), so about 2.5% may be the shared region's. T-0541 is not reopened for that;
  whether it should be is the user's call. Fresh `buffered` is the slowest cell, 420 faults a
  frame more than kept: T-0564.

Found on the way: `SCOPE_DISCARD` off gave `words` 28.6 to 34.4 MiB and moved neither
`json` nor `ecs_frames`; `SCOPE_DECAY` off moved nothing in `ecs_frames`.

**The "still open" of the evening run, against v0.4.0** (`bench_ab.py --base v0.4.0`, 9
runs, clang, not `cl`, which `bench_ab.py` does not build with):

| Program | v0.4.0 | now | | Peak | Faults |
|---|---:|---:|---:|---|---|
| `short_threads` | 1022 ms | 964 ms | 0.94x | 6.6 to 4.0 MiB | 105,073 to 79,510 |
| `words` | 164 ms | 149 ms | 0.91x | 33.5 to 28.6 MiB | 15,168 to 9,125 |
| `parse_then_build` | 344 ms | 295 ms | 0.86x | 326.3 to 172.3 MiB | 132,103 to 95,577 |
| `nbody` | 244 ms | 240 ms | 0.98x | 6.7 to 4.5 MiB | 1,903 to 1,224 |
| `json` | 169 ms | 153 ms | 0.91x | 173.6 to 149.1 MiB | 60,375 to 38,407 |
| `frame_systems` | 12,084 ms | 3,110 ms | 0.26x | 20.1 to 22.0 MiB | 1,575,279 to 13,948 |

None is slower than 0.4 on this machine. `frame_systems`' 1.9 MiB more is the stack keeping
a recurring frame's peak (section 3 of `docs/memory.md`). `json` on the i7-7700 with `cl`
stays T-0509's.

## Where the code is

| What | Where |
|---|---|
| How to build and run on Windows | "How to measure it on Windows" in `docs/tasks/T-0476-should-regions-keep-arrays-growing-hashmap.md` |
| The tools | `tools/bench_memory.py`, `tools/bench_server.py`, `tools/bench_frame_systems.py` |
| The morning's numbers | `tests/bench_programs/frame_systems/windows-stack-2026-12-08.md` |
