---
id: T-0788
title: A huge or negative count makes containers overlap other memory
milestone: M12
status: done
kind: bug
area: stdlib
---

From the audit of 2026-12-22, [AUD-05](../audit-2026-12-22.md#aud-05): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**Done** (2026-12-22, r312): a container asked for too much panics with "capacity overflow" at the
line that asked, in every build.

- `std/memory/capacity.dz` is the one place that says how much is too much: `LARGEST_ALLOCATION`,
  half the address space; `array_bytes(count, size, loc)`, the bytes of an array or the panic; and
  `room_for(len, additional, loc)`, a length grown or the panic.
- Every count a program gives a container goes through them, in a constructor, `reserve`, `resize`
  or `repeat`: `List`, `Deque`, `HashMap`, `BitSet`, and both `String` layouts. `BinaryHeap`,
  `SlotMap` and `HashSet` are made of those. A `HashMap` checks before it doubles towards the
  capacity it was asked for, a loop that never ended.
- **A `List` or a `String` growing by itself is not checked in 64 bits**: twice memory the program
  already has cannot wrap there. In 32 bits it can, and is (`grown_bytes`, `string_32.dz`). The
  first version checked every growth, and `make_room` and `leave_inside` no longer inlined:
  `parse_then_build` ran 10.6% more instructions and `frame` 5.9%, 8 to 10% more time.
- **The allocators are not checked**, though the audit suggested it: with a size of at most half
  the address space no sum in them wraps, and a check there would be paid on every allocation. The
  `Allocator` trait's documentation says it is the caller's to keep to; only `std` calls one.

Tests: `tests/run/capacity_overflow`, whose 41 wrong requests each run on their own
(`a_container_asked_for_too_much_panics_at_the_line`), and whose plain run is requests that are
large and right. On a 32-bit `usize` the same arithmetic was reasoned through, not run.

**Measured** with `bench_ab --instructions`, below: no program past 1% in instructions, 3% in time, or
the pins in memory. The two rows it marks, `ecs_frames`'s buffered forms at 1.0057x, are the loop of
`snapshot_buffered`, which pushes into one list and counts in another: clang gives it two
instructions more an element, and one fewer to the same loop in `snapshot` (the default form,
0.9973x), now that the `resize` before it calls one function more. Neither shows in the time. Not
measured on Windows.

| program | ms before | ms after |  | MiB before | MiB after | faults before | faults after | Minstr before | Minstr after |  | changed |
|---|---|---|---|---|---|---|---|---|---|---|---|
| astar | 304.4 | 303.4 | 0.997x | 9.7 | 9.7 | 4391 | 4390 | 3320.9 | 3320.9 | 1.0000x |  |
| double_buffer | 740.5 | 736.3 | 0.994x | 10.6 | 10.6 | 3902 | 3903 | 11057.8 | 11057.8 | 1.0000x |  |
| double_buffer run | 728.9 | 731.8 | 1.004x | 7.5 | 7.5 | 2372 | 2374 | 11056.4 | 11056.4 | 1.0000x |  |
| ecs | 125.3 | 126.0 | 1.006x | 2.0 | 2.0 | 136 | 136 | 3091.5 | 3091.5 | 1.0000x |  |
| ecs_frames | 225.4 | 224.0 | 0.994x | 11.0 | 10.9 | 2540 | 2539 | 4368.8 | 4356.8 | 0.9973x |  |
| ecs_frames fresh alone | 232.0 | 231.4 | 0.997x | 10.2 | 10.2 | 2292 | 2292 | 4317.8 | 4305.8 | 0.9972x |  |
| ecs_frames kept lent | 216.5 | 216.5 | 1.000x | 9.7 | 9.6 | 2163 | 2163 | 4237.1 | 4237.1 | 1.0000x |  |
| ecs_frames kept alone | 232.4 | 233.6 | 1.005x | 9.1 | 9.1 | 1998 | 1998 | 4234.9 | 4234.9 | 1.0000x |  |
| ecs_frames fresh buffered | 222.6 | 223.8 | 1.005x | 10.5 | 10.6 | 2363 | 2362 | 4187.6 | 4211.5 | 1.0057x | instructions worse |
| ecs_frames kept buffered | 221.1 | 223.4 | 1.011x | 10.5 | 10.5 | 2347 | 2348 | 4178.2 | 4202.2 | 1.0057x | instructions worse |
| expr | 93.0 | 93.5 | 1.005x | 87.2 | 86.6 | 3515 | 3256 | 1022.6 | 1022.7 | 1.0001x |  |
| frame | 184.2 | 184.4 | 1.001x | 2.8 | 2.9 | 397 | 396 | 2815.3 | 2815.3 | 1.0000x |  |
| frame_systems | 3135.5 | 3136.4 | 1.000x | 21.1 | 21.1 | 6780 | 6780 | 39621.8 | 39622.3 | 1.0000x |  |
| frame_temps | 227.5 | 223.1 | 0.980x | 5.6 | 5.6 | 1920 | 1920 | 5116.2 | 5116.2 | 1.0000x |  |
| generics | 494.9 | 495.9 | 1.002x | 15.6 | 15.7 | 2161 | 2159 | 3842.2 | 3843.0 | 1.0002x |  |
| json | 125.5 | 126.0 | 1.005x | 151.0 | 151.0 | 5596 | 5596 | 1700.9 | 1700.9 | 1.0000x |  |
| load_once | 71.7 | 72.3 | 1.008x | 125.6 | 125.7 | 4742 | 4740 | 808.4 | 808.4 | 1.0000x |  |
| nbody | 264.5 | 264.4 | 1.000x | 2.1 | 2.2 | 245 | 249 | 27852.5 | 27852.5 | 1.0000x |  |
| parse_then_build | 169.3 | 168.0 | 0.992x | 172.0 | 172.0 | 35959 | 35959 | 2871.7 | 2871.7 | 1.0000x |  |
| raytrace | 468.5 | 467.0 | 0.997x | 3.2 | 3.3 | 480 | 480 | 5505.6 | 5505.6 | 1.0000x |  |
| short_threads | 377.2 | 382.8 | 1.015x | 1.8 | 1.9 | 110 | 110 | 330.2 | 330.2 | 1.0001x |  |
| words | 128.6 | 130.3 | 1.014x | 27.7 | 27.8 | 2267 | 2266 | 1623.4 | 1624.6 | 1.0007x |  |

## Where the code is

As of `7667dfba`:

- `list.dz`, about line 129
- `deque.dz`, about line 98
- `string.dz`, about line 408
- `hash_map.dz`, about line 392
- `string_32.dz`
- `heap.dz`
- `scope_arena.dz`
- `scope_pool.dz`
- `shared_arena.dz`
