---
id: T-0833
title: Memory shared with parallel code ignores alignments above 16
milestone: M22
status: done
kind: bug
area: memory
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-34](../audit-2026-12-22.md#aud-34): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `shared_arena.dz`

Done 2026-12-23. The shared region's blocks of their own (`big_alloc`, `grow_big`) and those it keeps for
reuse (`take_kept`) take the alignment asked for; a block's header holds how far into its `malloc` it
starts, so it is freed from there. `tests/run/parallel_over_aligned` grows lists of 32- and 64-byte aligned C
structs on threads beside lists of bytes: about 30,000 of 456,270 elements were off their alignment, and
none is, on TCC, clang, gcc and cl, tracked and not.

Measured with `tools/bench_ab.py`, `99a75c21` against both `std` changes of the night (T-0832 and T-0833), clang
`--release` on Windows, median of 7 runs a side. The programs marked * were timed again with 15 runs, the
machine idle, since the first run had them 3 to 6% slower while other work ran beside it.

| program | ms before | ms after |  | MiB before | MiB after | faults before | faults after |
|---|---|---|---|---|---|---|---|
| astar | 670.2 | 668.9 | 0.998x | 11.4 | 11.4 | 8039 | 8038 |
| double_buffer | 1772.8 | 1727.2 | 0.974x | 13.2 | 13.2 | 5073 | 5074 |
| double_buffer run | 1985.0 | 1608.8 | 0.810x | 10.1 | 10.1 | 3523 | 3524 |
| ecs | 344.5 | 349.0 | 1.013x | 4.6 | 4.6 | 1279 | 1279 |
| ecs_frames * | 491.7 | 486.6 | 0.989x | 14.4 | 14.4 | 4372 | 4374 |
| ecs_frames fresh alone * | 550.4 | 551.1 | 1.001x | 13.1 | 13.1 | 3553 | 3552 |
| ecs_frames kept lent * | 481.3 | 485.8 | 1.009x | 13.4 | 13.4 | 3753 | 3757 |
| ecs_frames kept alone * | 520.9 | 526.4 | 1.010x | 11.9 | 11.9 | 3246 | 3247 |
| ecs_frames fresh buffered * | 492.7 | 483.9 | 0.982x | 13.8 | 13.8 | 3662 | 3663 |
| ecs_frames kept buffered * | 486.4 | 492.6 | 1.013x | 13.7 | 13.7 | 3636 | 3636 |
| expr | 208.1 | 205.4 | 0.987x | 86.4 | 86.4 | 22692 | 22696 |
| frame | 478.7 | 483.2 | 1.009x | 5.3 | 5.3 | 1539 | 1537 |
| frame_systems | 6054.1 | 6129.8 | 1.013x | 22.6 | 22.6 | 14129 | 14128 |
| frame_temps | 488.6 | 484.3 | 0.991x | 8.2 | 8.2 | 3072 | 3069 |
| generics | 975.6 | 972.3 | 0.997x | 16.2 | 16.2 | 5405 | 5405 |
| json * | 262.5 | 264.8 | 1.009x | 149.7 | 149.7 | 38582 | 38582 |
| load_once | 180.1 | 182.0 | 1.010x | 133.2 | 133.2 | 96731 | 96732 |
| nbody | 717.2 | 711.3 | 0.992x | 5.1 | 5.1 | 1404 | 1405 |
| parse_then_build | 529.1 | 531.8 | 1.005x | 172.9 | 172.9 | 95747 | 95743 |
| raytrace * | 1150.5 | 1140.7 | 0.991x | 5.6 | 5.6 | 1620 | 1620 |
| short_threads | 2237.2 | 2294.7 | 1.026x | 4.6 | 4.6 | 79702 | 79683 |
| words | 368.5 | 355.8 | 0.965x | 29.2 | 29.2 | 9309 | 9309 |

No program is worse. Not measured on Linux or macOS.
