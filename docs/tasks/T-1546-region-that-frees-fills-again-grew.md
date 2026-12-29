---
id: T-1546
title: A region that frees and fills again grew for ever
milestone: M22
status: done
kind: bug
area: std
filed: 2026-12-29
---

A game's log that keeps its last 40 lines, the oldest taken out as each new one comes, in a world that lives as long as the program: its region grew for as long as the program ran. After a million lines of 20 to 219 bytes the
program held 82 MiB, of which the lines were some 5 KiB, and after three and a half times as many, 285. The heap holds 3.6 throughout. So in 0.6 and before it: until T-0495 no small block was used again at all.

**Why.** Three ways of losing a block for good, each small. A freed block, a hole, was given out whole for anything smaller, and is freed by the size it was asked for: what it had over was never seen again, so holes only got
smaller and each big text took new memory. A block under 16 bytes was not kept at all. And a hole at an address that is no multiple of 8, after a text of an odd length, stood at the head of its list for good, in the way of the
ones behind it, where what was wanted needs to be aligned.

**Now** (docs/memory.md, section 5): blocks are multiples of 8 and no less than 16, what a hole has over is a hole, and a region whose holes are half of its chunk joins those side by side, and looks among all of them, before it grows.
A region that frees little does none of it.

Two mistakes of the first version, found by measuring it again. A block divided counted its rest as freed, so one big free block had the region put in order at nearly every allocation. And a list filled as the last thing
in its region grows where it is, by making the region longer, which asked nothing of the free half behind it: 17 MiB after 300,000 turns and 134 after ten times as many.

A million turns of each, 300,000 of the lists, clang `--release`, Windows: seconds and peak MiB.

| What the list is given | before | after | on the heap |
|---|---|---|---|
| cleared, four lines pushed | 0.35 s, 3.6 MiB | 0.32 s, 3.6 MiB | 0.31 s, 3.5 MiB |
| the oldest out, texts of 20 to 219 bytes | 81.7 MiB | 0.18 to 0.20 s, 3.6 MiB | 0.20 s, 3.6 MiB |
| any out, texts of 20 to 996 bytes | 0.65 s, 437.7 MiB | 0.65 s, 3.6 MiB | 0.68 s, 3.8 MiB |
| the oldest out, `Box<i32>` | 18.8 MiB | 3.6 MiB | |
| the oldest out, texts and boxes of 16 bytes | 0.12 s, 84.7 MiB | 0.20 s, 3.6 MiB | 0.17 s, 3.5 MiB |
| the oldest out, lists of 5 to 94 numbers | 86.9 MiB | 0.05 s, 3.6 MiB | |
| a map of 64 keys, each replaced | 0.24 s, 107.7 MiB | 0.25 s, 3.6 MiB | |
| all of them in one region, 4 million turns | 2.11 s, 783.9 MiB | 2.46 s, 6.6 MiB | |

The last is 6.4 MiB after a tenth of the turns, and was 81.9.

`tests/run/region_refilled` does the same with less, and reads back what each text, box and list held: up to 94 MiB more before, none after.

**Measured** with `bench_ab` against c65dbdfb, with T-1435, T-1545 and T-1547 in it: clang, `--release`, 7 runs a side, Windows. Not measured on Linux but by CI's pins.

| program | ms before | ms after |  | MiB before | MiB after | faults before | faults after | changed |
|---|---|---|---|---|---|---|---|---|
| astar | 302.3 | 299.2 | 0.990x | 10.8 | 10.8 | 7758 | 7713 |  |
| double_buffer | 838.3 | 834.3 | 0.995x | 12.6 | 12.6 | 4790 | 4785 |  |
| double_buffer run | 822.0 | 823.4 | 1.002x | 9.5 | 9.5 | 3242 | 3246 |  |
| ecs | 145.5 | 145.7 | 1.002x | 3.7 | 3.7 | 998 | 998 |  |
| ecs_frames | 220.6 | 220.4 | 0.999x | 14.2 | 13.8 | 4194 | 4202 |  |
| ecs_frames fresh alone | 220.6 | 222.0 | 1.006x | 12.5 | 12.5 | 3276 | 3275 |  |
| ecs_frames kept lent | 215.6 | 217.1 | 1.007x | 13.1 | 13.1 | 3579 | 3579 |  |
| ecs_frames kept alone | 222.0 | 221.1 | 0.996x | 11.3 | 11.3 | 2967 | 2970 |  |
| ecs_frames fresh buffered | 209.5 | 206.6 | 0.986x | 13.2 | 13.1 | 3487 | 3461 |  |
| ecs_frames kept buffered | 208.8 | 208.3 | 0.997x | 13.1 | 13.1 | 3462 | 3467 |  |
| expr | 114.7 | 116.6 | 1.016x | 85.9 | 85.8 | 22432 | 22413 |  |
| frame | 203.7 | 209.8 | 1.030x | 4.7 | 4.7 | 1258 | 1257 |  |
| frame_systems | 2832.5 | 2818.2 | 0.995x | 22.0 | 22.1 | 13854 | 13881 |  |
| frame_temps | 215.7 | 219.3 | 1.017x | 7.6 | 7.6 | 2793 | 2791 |  |
| generics | 599.3 | 598.4 | 0.998x | 15.6 | 15.6 | 5127 | 5125 |  |
| json | 143.5 | 142.4 | 0.992x | 149.1 | 149.1 | 38305 | 38306 |  |
| load_once | 105.6 | 107.2 | 1.015x | 132.6 | 132.6 | 96454 | 96448 |  |
| nbody | 258.1 | 260.6 | 1.010x | 4.5 | 4.4 | 1229 | 1211 |  |
| parse_then_build | 278.2 | 280.8 | 1.009x | 172.3 | 172.4 | 95481 | 95484 |  |
| raytrace | 532.6 | 531.4 | 0.998x | 5.0 | 5.0 | 1340 | 1340 |  |
| short_threads | 949.0 | 913.3 | 0.962x | 4.0 | 4.0 | 79527 | 79504 | time better |
| words | 159.9 | 153.9 | 0.963x | 28.6 | 28.4 | 9025 | 8954 |  |

`frame` and `frame_temps` alone, 31 runs a side: 1.005x and 0.990x. `bench_pins`, clang and cl: every row within its pin.

The allocator by itself, made public in a compiler of its own for that: 340 regions, each given 60,000 allocations, moves and frees at random, of 1 byte to 90,000 at 1 to 64, each block written whole and read as it is moved or freed. Nothing wrong.

Found by asking what T-1547 would cost a list refilled on every frame: it would have moved such lists' texts from the heap to a region, and the program that measures it went from 3.7 MiB to 263.

CI held the pins on every system. One row moved, on Windows with clang: `ecs_frames fresh buffered`, pinned at 13676 KiB and 3518 faults, read 12480 and 3215, better by more than the tolerance. Three things add up. The pin was made on
another machine, and CI has read about 800 KiB less for this row since. A run of it ends at one of two sizes about 270 KiB apart, 12876 or 12596 before this change. And both are about 130 KiB less with it, 12752 or 12480, of which this
time two runs of three were the lower. The row is pinned as CI measured it.

## Where the code is

| What | Where |
|---|---|
| All of it | `crates/dz_project/src/std/memory/scope_arena.dz`: `rounded`, `split_spare`, `half_spare`, `fit_spare`, `tidy` |
| The test | `tests/run/region_refilled` |
