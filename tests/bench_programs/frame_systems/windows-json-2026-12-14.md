# json on the i7-7700, 2026-12-14: the region stack's pages faulted slowly (T-0509)

`master` at 22fdd26f measured against 0.4 on the machine T-0509 was for, the cause of its
slower parse found, and fixed in the Windows pages natives. `master` is that commit built with
`cargo build --release -p dz` (`C:/dz/master-22fdd26/dz.exe`); `v040` is
`C:/dz/v040/dz.exe`, the 0.4 binary of the earlier Windows runs; `fix` is the working tree
of T-0509's commit.

- CPU: Intel64 Family 6 Model 158 Stepping 9, GenuineIntel (8 threads), an i7-7700
- OS: Windows-10-10.0.19045-SP0, with virtualization-based security running and no service
  of it on
- `cl`: Microsoft (R) C/C++ Optimizing Compiler Version 19.51.36257 for x64 (Visual Studio
  18 Community)
- `clang`: clang version 21.1.8 (`C:\LLVM\bin`)

A Vite dev server of the user's (`node`) kept about two of the 8 threads busy for the whole
session, and a game one or two more in its last hour, so times are slower and noisier than
on 2026-12-09, and they differ from table to table. Every comparison below alternates its
sides; compare within a table. Peak memory and page faults do not depend on it.

## 1. The program is level with 0.4 now; its parse is not

`bench_memory.py --cc cl --runs 5 --build v040=C:/dz/v040/dz.exe --build now=… json`, the
task's step 2, then 11 runs with each compiler:

| Runs, compiler | heap | v040 | `master` | `master` / v040 |
|---|---:|---:|---:|---:|
| 5, `cl` | 0.460 s | 0.351 s, 172.8 MiB, 60125 faults | 0.328 s, 148.2 MiB, 38191 | 0.93 |
| 11, `cl` | 0.377 s | 0.298 s, 172.9 MiB, 60133 | 0.283 s, 148.2 MiB, 38192 | 0.95 |
| 11, clang | 0.372 s | 0.265 s, 173.0 MiB, 60127 | 0.259 s, 148.2 MiB, 38191 | 0.98 |

The whole program is no longer slower than 0.4 here: T-0489's 24-byte `String` and what
came after it closed the 14%. But timed phase by phase, in a copy of the program that reads
`Instant` between its phases (`cl`, median of 11 runs, alternating, ms):

| Phase | v040 | `master` | `master` − v040 |
|---|---:|---:|---:|
| generate | 57.6 | 46.2 | −11.4 |
| parse | 92.8 | 115.7 | **+22.9** |
| `to_records` | 32.8 | 28.9 | −3.9 |
| `to_json` | 75.5 | 57.5 | −18.0 |
| checksum | 13.2 | 13.3 | +0.1 |
| free the tree, records and output | 21.8 | 24.7 | +2.9 |
| free the input text | 1.2 | 0.9 | −0.3 |

Repeated runs agree to a few ms: the parse is 21 to 25 ms slower than 0.4's, and the other
phases make it up. These are the two phases the i5-13500 showed too (2.5 and 4.7 ms there).

## 2. Where the parse's time goes

Profiled as T-0480 did (Visual Studio's collector at 4 kHz, decoded by `xperf`), three runs
of each build, each phase told apart by the program's own functions on the stack. The
kernel's own symbols did not load (its update of 2026-12-09 is newer than the cached
`ntkrnlmp.pdb`), so the kernel is one row:

| | v040 | `master` |
|---|---:|---:|
| whole run | 354.8 ms | 341.9 ms |
| of it in the kernel | 51.4 | 49.5 |
| parse | 127.2 | 140.2 |
| of it in the program | 103.6 | 114.1 |
| of it in the kernel | 22.6 | 26.1 |

The parse's functions, ms a run: `Parser::object` 13.4 to 19.4, `ScopeArena::alloc` 0 to
3.7 (out of line now), `Parser::number` 18.2 to 20.6, `resize_in_place` 0 to 1.6,
`Parser::array` 3.6 to 5.1; `Parser::string` 28.2 to 21.3 and `realloc` 9.2 to 7.3 came
down. The extra time is spread over the code that writes into fresh memory, and only 3.5 ms
of it shows as the kernel's.

Page faults by phase, counted by stopping a copy of the program after each phase:

| Phase | v040 | `master` |
|---|---:|---:|
| generate | 13832 | 5083 |
| parse | 31630 | 25982 |
| `to_records` | 7245 | 3837 |
| `to_json` | 7379 | 3305 |
| whole run | 60094 | 38213 |
| peak after the parse | 142.2 MiB | 120.4 MiB |

Both builds grow by about 100 MiB while parsing, and `master` takes fewer faults doing it.

## 3. Experiments: it is where the stack's pages come from

Each a `dz` with one change to `std`, not kept; the parse in ms, alternating with `master`
and v040 in each run:

| Build | parse | `master` in the same run | v040 |
|---|---:|---:|---:|
| holes never reused (`take_spare` answers null below `SCOPE_LARGE`) | 125.1 | 117.9 | |
| the regions on heap chunks, no stack (`has_stack` false) | 91.0, 101.0 | 112.9 | 91.8 |
| no cap on the doubling (`grow_on_stack`) | 111.3 | 112.9 | |
| `SCOPE_COMMIT` 8 MiB, eight times fewer commits | 112.5 | 112.9 | |

On heap chunks the parse takes 0.4's time with the same 26,000 faults as `master` (whole
program 263.8 against 286.9 ms). Reusing holes, the doubling and the number of commits are
not it. What differs is where the faulted pages come from: the heap's from `HeapAlloc`, whose
big blocks Windows reserves and commits in one call, the stack's from a 16 GiB reservation
committed a MiB at a time.

## 4. What a first touch costs, by where the page came from

A C program of its own, outside the repository: each case touches 128 MiB, one write per
4 KiB page, in a process of its own, and prints the time per page; the page faults are the
same in every case, one a page.

| Case | Where the 128 MiB came from | µs a page, fastest | median |
|---:|---|---:|---:|
| 1 | reserved and committed in one call | 0.63 | 0.65 |
| 4 | `malloc` | 0.63 | 0.71 |
| 6 | a MiB reserved and committed at a time, as a heap's big chunks | 0.73 | 0.75 |
| 9 | a placeholder, each MiB split off and replaced by a piece | 0.70 | 0.74 |
| 12 | as 9, the pieces given back to the placeholder, joined, and replaced again | 0.70 | 0.76 |
| 2 | 16 GiB reserved, each MiB committed just before it is touched: the stack | 1.59 | 1.78 |
| 3 | 16 GiB reserved, the 128 MiB committed in one call | 1.54 | 1.66 |
| 5 | 128 MiB reserved, each MiB committed | 1.44 | 1.62 |
| 7 | as 2, reserved read-write | 1.47 | 1.76 |
| 10 | as 2, each MiB given to `PrefetchVirtualMemory` | 1.77 | 1.87 |
| 11 | as 9, the pieces decommitted and committed again where they are | 1.55 | 1.60 |

Seven runs of each, alternating.

The stack is case 2: a page committed into a range reserved before costs about twice what a
page of `malloc`'s does, though the commit itself is cheap (150 µs for 128 MiB, timed apart).
Neither reserving read-write (7) nor `PrefetchVirtualMemory` (10) helps. Pages reserved and
committed in one call are the cheap kind (1, 6), and so are pieces of a placeholder (9):
Windows 10 1803's placeholders let a range stay one reservation while each part of it is
replaced by an allocation reserved and committed at once. A piece decommitted and committed
again where it is is the slow kind once more (11); one given back to its placeholder and
replaced again is not (12).

## 5. What placeholders allow, and what each call costs

Probed one call at a time on this machine:

- A placeholder splits anywhere, at any page; a split that would leave it whole fails (487).
  A replacement must cover one placeholder exactly.
- No call crosses from one piece to the next: `VirtualFree(MEM_DECOMMIT)` (87),
  `VirtualAlloc(MEM_COMMIT)` (487) and `DiscardVirtualMemory` (87) all fail across two, and
  work within one. A failed call changes nothing.
- A piece goes back to a placeholder by its start and its exact size, partly decommitted or
  not; two or more placeholders that touch join into one (`MEM_COALESCE_PLACEHOLDERS`), one
  alone does not (487).
- A placeholder's allocation has no protection (`PAGE_NOACCESS`), a piece's read and write,
  whatever state its pages are in; a plain reservation's is none too, and splitting it fails.
- `VirtualQuery` walks the page tables of the run of pages it reports: 5.7 µs at a 1 MiB
  piece's start, 9.8 µs at a 16 GiB placeholder's, 1.3 ms at a plain reservation's 128 MiB
  committed. `QueryVirtualMemoryInformation` reads the allocation itself, its start, size and
  how much of it is committed, in 0.85 µs at any of them.

| Call | Cost |
|---|---:|
| split 1 MiB off a placeholder | 2.0 µs |
| replace a 1 MiB placeholder with a committed piece | 2.9 µs |
| give back an untouched 1 MiB piece | 2.7 µs |
| give back a touched 1 MiB piece | 90.7 µs, 0.35 µs a page |
| join two placeholders | 1.7 µs |

Giving back 128 MiB of touched 1 MiB pieces (median of 21 runs, alternating): one
`MEM_DECOMMIT` over a plain reservation 9.4 ms; each piece decommitted 11.1 ms; each given
back to a placeholder and all joined 12.5 ms; each decommitted and then given back 13.1 ms.

## 6. Why a piece is cheaper, and the pages it costs

The first `n` pages of a committed MiB written in order, then the working set counted:

| Pages written | plain reservation: resident, faults | piece: resident, faults |
|---:|---:|---:|
| 1, 4, 10, 16 | 1, 4, 10, 16 | 1, 4, 10, 16 |
| 17 | 17 | 32 |
| 20 | 20 | 32 |
| 40 | 40 | 48 |
| 10, backwards | 10 | 10 |

In a piece, once writes in order pass its first 64 KiB, a fault into the next aligned
64 KiB maps all 16 of its pages (counted as 16 faults); in a plain reservation a fault maps
its page. That is most of why a piece is cheaper: touching one page in every 16, in order,
costs about the same both ways (1.2 to 1.5 µs a touch), touching every page 0.59 µs a page in
a piece against 1.50.

What it costs: a piece being filled holds up to 15 committed pages beyond the last one
written. `ecs_frames`' forms whose world is in a function's region (`alone`, `buffered`)
grow eight slots and the stack at once, and hold 79 to 93 pages more at their peak (7 runs
each, `clang`, against 2,812 to 3,374 faults):

| Form | `master` | the fix | the fix, plain reservations |
|---|---:|---:|---:|
| kept alone | 2812 faults, 10504 KiB | 2896, 10828 | 2818, 10520 |
| fresh alone | 3109, 11676 | 3200, 12044 | 3113, 11692 |
| kept buffered | 3126, 12132 | 3219, 12504 | 3131, 12148 |
| kept lent | 3374, 12604 | 3383, 12580 | 3382, 12608 |

"Plain reservations" is the fix with its reservations made plain by a switch of an
experiment build, not kept: so the pages come from the pieces, not from the walks. Counted by
allocation at that peak, all 79 are in the slots' reservation, each slot resident to the end
of the 64 KiB holding its last written page (slot 0 to 512 KiB with placeholders, 472 without).
Nowhere else did a pattern take a page more: a stack grown to 2 to 128 MiB and trimmed, 3 to
200 times, 64 slots grown and trimmed, and `ecs_frames`' own calls replayed with every
committed page written, each took the same faults and working set both ways. A program with
many slots filling at once would hold at most 60 KiB more for each.

## 7. `json` after the fix

Each phase timed (`cl`, median of 11 runs, alternating, ms):

| Phase | v040 | `master` | fix |
|---|---:|---:|---:|
| generate | 65.1 | 53.9 | 50.1 |
| parse | 112.1 | 142.9 | 113.2 |
| `to_records` | 37.1 | 35.1 | 30.3 |
| `to_json` | 89.1 | 67.8 | 71.8 |
| checksum | 13.6 | 13.6 | 13.6 |
| free the tree, records and output | 26.9 | 28.9 | 33.9 |
| free the input text | 1.3 | 1.0 | 1.4 |
| all phases | 347.5 | 344.5 | 313.4 |
| the whole run | 378.0 | 356.9 | 326.5 |

The parse is 0.4's again. Freeing at the end is 5 ms slower than `master`: each piece is given
back by a call of its own (section 5). Each native's calls and time over a run, counted by an
instrumented build of each side (`clang`, median of 5 runs, ms):

| Program | commits | `master`: commit, decommit | fix: commit, decommit |
|---|---:|---:|---:|
| json | 139, 167 MiB | 0.74, 8.31 | 1.59, 12.86 |
| parse_then_build | 121, 155 MiB | 1.24, 17.78 | 3.28, 20.69 |
| load_once | 13, 128 MiB | 0.25, 9.21 | 0.17, 12.53 |
| double_buffer | 31, 24 MiB | 0.15, 1.32 | 0.32, 1.63 |
| generics | 18, 19 MiB | 0.19, 2.02 | 0.44, 2.09 |
| frame_temps | 16, 8 MiB | 0.07, 0.80 | 0.17, 1.02 |
| ecs_frames | 2, 0.1 MiB | 0.01, 0.01 | 0.03, 0.01 |

## 8. The suite: `master` against the fix

`python tools/bench_ab.py --cc clang --runs 7 --base C:/dz/master-22fdd26/dz.exe --head
C:/dz/t0509/dz.exe` (`t0509` is the fix as measured throughout, its natives this commit's but
for three lines of their comment, added after):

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

It marks a time row when its median and its fastest run both moved 2% the same way. Three are
marked worse: `double_buffer` (1.021x) and two of `ecs_frames`' forms (1.024x, 1.021x). The
natives cost `double_buffer` 0.5 ms more of 1,600, and `ecs_frames` 0.02 ms, which commits
0.1 MiB through them; these moves are under the 3% that the same build on both sides reaches
on Windows, and `ecs_frames`' forms moved both ways (0.93x to 1.07x). Again with 11 runs:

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

None is marked worse, and the run is mostly noise: the same two builds put `ecs_frames kept
alone` at 1.161x and `kept buffered` at 0.805x, and `json`'s median at 1.087x where its
fastest run did not agree. Later, with the game's load lighter, the medians and the fastest
of 11 runs each (`clang`, alternating, wall ms; a scratch script, not `bench_ab`):

| Program | `master` | fix | fix / `master` |
|---|---:|---:|---:|
| json | 272.9 (265.2) | 254.9 (243.0) | 0.934 (0.916) |
| parse_then_build | 609.1 (589.5) | 572.4 (547.3) | 0.940 (0.928) |
| double_buffer | 1357.3 (1260.8) | 1353.1 (1277.6) | 0.997 (1.013) |
| ecs_frames kept alone | 456.8 (422.7) | 462.6 (413.2) | 1.013 (0.978) |

## 9. Against 0.4 and `master`, the task's four programs and two more

`python tools/bench_memory.py --cc cl --runs 7 --build v040=C:/dz/v040/dz.exe --build
master=C:/dz/master-22fdd26/dz.exe --build fix=C:/dz/t0509/dz.exe json parse_then_build words
expr load_once frame_systems`, with a game running beside the Vite server, so every time is
two to four times what it was in section 1 and moves more from run to run; compare within a
program:

| Program | Build | Run | / heap | Peak | Page faults |
|---|---|---:|---:|---:|---:|
| json | heap | 1.179 s | 1.00 | 169.2 MiB | 58714 |
| json | v040 | 1.132 s | 0.96 | 172.8 MiB | 60180 |
| json | master | 1.189 s | 1.01 | 148.2 MiB | 38200 |
| json | fix | 0.880 s | 0.75 | 148.4 MiB | 38239 |
| parse_then_build | heap | 1.764 s | 1.00 | 211.6 MiB | 139903 |
| parse_then_build | v040 | 1.103 s | 0.63 | 325.5 MiB | 131979 |
| parse_then_build | master | 1.086 s | 0.62 | 171.6 MiB | 95397 |
| parse_then_build | fix | 0.984 s | 0.56 | 171.6 MiB | 95402 |
| words | heap | 0.530 s | 1.00 | 32.7 MiB | 14871 |
| words | v040 | 0.528 s | 1.00 | 32.8 MiB | 14862 |
| words | master | 0.534 s | 1.01 | 27.8 MiB | 8933 |
| words | fix | 0.524 s | 0.99 | 27.9 MiB | 8947 |
| expr | heap | 0.667 s | 1.00 | 110.6 MiB | 49894 |
| expr | v040 | 0.431 s | 0.65 | 110.6 MiB | 49892 |
| expr | master | 0.397 s | 0.60 | 85.1 MiB | 22361 |
| expr | fix | 0.349 s | 0.52 | 85.1 MiB | 22352 |
| load_once | heap | 0.347 s | 1.00 | 134.0 MiB | 129505 |
| load_once | v040 | 0.422 s | 1.22 | 134.1 MiB | 129509 |
| load_once | master | 0.334 s | 0.96 | 131.9 MiB | 96377 |
| load_once | fix | 0.257 s | 0.74 | 131.9 MiB | 96389 |
| frame_systems | heap | 10.264 s | 1.00 | 19.8 MiB | 850910 |
| frame_systems | v040 | 10.179 s | 0.99 | 19.4 MiB | 819910 |
| frame_systems | master | 5.080 s | 0.49 | 21.3 MiB | 11105 |
| frame_systems | fix | 4.957 s | 0.48 | 21.3 MiB | 11129 |

Under that load the gaps are wider than in any quieter run (`json` 0.74 of `master`'s time,
`load_once` 0.77), so read the times as which way each moved; the peaks and faults stand.

## 10. Peak and faults: the pins

`python tools/bench_pins.py --cc clang` and `--cc cl` with this tree's `dz` fail here in two
`ecs_frames` rows, each "memory better" by about 1.07 MiB, and `master`'s `dz` fails here in
four, all better: every row on this machine is 0.7 to 0.9 MiB under the pins, which CI's
runners made, `nbody` (3,668 KiB against 4,592) as much as any. Between `master` and the fix,
every row moved by less than the pins' tolerance (section 6 has the most, 372 KiB). CI holds
them on its runners.

## 11. Not measured

- **Windows 11.** The i5-13500 never showed `json`'s gap (T-0509's 2026-12-09 and
  2026-12-14 sections). If its pages fault at one cost wherever they came from, the fix
  costs it what the natives cost (section 7: 5.4 ms of `json`'s run) and buys nothing.
- **TCC** is not installed here; the runtime declares for it all it uses of Windows past
  Windows Server 2003, as before. CI's Windows row builds with the bundled TCC. The natives
  built warning-free with `-Werror` by MinGW gcc 13.1 and clang 21.1.8 and with `/WX` by `cl`,
  `region_stack`, `threads`, `region_large_reuse`, `slot_map` and `foreign_thread_regions`,
  debug and release, and printed what each expects.

## Appendix: the probe

Section 4's cases 1, 2, 4 and 9, for another machine (T-0658). On the i7-7700 it gave 0.67,
1.64, 0.67 and 0.83 µs a page (medians of 5).

```c
// What a first touch of a page costs on Windows by where it came from (T-0509). Each case
// touches 128 MiB, one write a page, 1 MiB at a time: `probe 1|2|4|9`, each in a process of
// its own, many times alternating. Build: cl -O2 probe.c
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

#define SIZE ((size_t)128 << 20)
#define STEP ((size_t)1 << 20)
#define WHOLE ((size_t)16 << 30)
#ifndef MEM_RESERVE_PLACEHOLDER
#define MEM_RESERVE_PLACEHOLDER 0x00040000
#define MEM_REPLACE_PLACEHOLDER 0x00004000
#define MEM_PRESERVE_PLACEHOLDER 0x00000002
#endif
typedef PVOID(WINAPI* Alloc2)(HANDLE, PVOID, SIZE_T, ULONG, ULONG, void*, ULONG);

static double now_us(void) {
    LARGE_INTEGER f, c;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&c);
    return (double)c.QuadPart * 1e6 / (double)f.QuadPart;
}
static void touch(volatile unsigned char* p) {
    for (size_t i = 0; i < STEP; i += 4096) p[i] = 1;
}

int main(int argc, char** argv) {
    const int which = argc > 1 ? atoi(argv[1]) : 0;
    Alloc2 alloc2 = (Alloc2)(void (*)(void))GetProcAddress(GetModuleHandleA("kernelbase.dll"), "VirtualAlloc2");
    unsigned char* p = NULL;
    const char* what = "";
    const double t0 = now_us();
    if (which == 1) {
        what = "reserved and committed in one call";
        p = VirtualAlloc(NULL, SIZE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
        for (size_t at = 0; at < SIZE; at += STEP) touch(p + at);
    } else if (which == 2) {
        what = "16 GiB reserved, each MiB committed just before it is touched (the region stack before T-0509)";
        p = VirtualAlloc(NULL, WHOLE, MEM_RESERVE, PAGE_NOACCESS);
        for (size_t at = 0; at < SIZE; at += STEP) {
            VirtualAlloc(p + at, STEP, MEM_COMMIT, PAGE_READWRITE);
            touch(p + at);
        }
    } else if (which == 4) {
        what = "malloc";
        p = malloc(SIZE);
        for (size_t at = 0; at < SIZE; at += STEP) touch(p + at);
    } else if (which == 9 && alloc2 != NULL) {
        what = "a 16 GiB placeholder, each MiB split off and replaced by a piece (T-0509)";
        p = alloc2(NULL, NULL, WHOLE, MEM_RESERVE | MEM_RESERVE_PLACEHOLDER, PAGE_NOACCESS, NULL, 0);
        for (size_t at = 0; at < SIZE; at += STEP) {
            VirtualFree(p + at, STEP, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER);
            alloc2(NULL, p + at, STEP, MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER, PAGE_READWRITE, NULL, 0);
            touch(p + at);
        }
    } else {
        fprintf(stderr, "usage: probe 1|2|4|9\n");
        return 2;
    }
    printf("%d\t%.3f us a page\t%s\n", which, (now_us() - t0) / (double)(SIZE / 4096), what);
    return 0;
}
```
