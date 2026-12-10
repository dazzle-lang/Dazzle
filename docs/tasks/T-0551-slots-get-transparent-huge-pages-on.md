---
id: T-0551
title: Slots get transparent huge pages on Linux, about 1 MiB more for each array in one
milestone: M22
status: done
kind: feature
area: memory
---

**Found and done on 2026-12-10**, measuring `ecs_frames`' forms (T-0549) on Linux (Debian 13,
kernel 6.12, transparent huge pages `always`). A world kept in an ordinary region for the whole
run (`alone`, `buffered`) peaked about 28 MiB above the same world in the shared region or on
the heap, and ran about 5% slower a frame.

## What was measured

Peak resident memory of `ecs_frames` after building its world, with no frames (`<units> 0 fresh
<world>`), clang, `--release`, before the change:

| Units | `lent` (shared region) | `alone` (ordinary region) |
|---:|---:|---:|
| 3,000 | 2.3 MiB | 2.4 MiB |
| 10,000 | 3.6 MiB | 32.6 MiB |
| 60,000 | 8.2 MiB | 34.8 MiB |
| 120,000 | 13.9 MiB | 35.5 MiB |

The jump came where the world's arrays pass `SCOPE_BIG` (64 KiB) and move to slots, and it was
the same at every size after; flat over the frames. `/proc/<pid>/smaps_rollup` showed 36 MiB of
the 40 MiB resident as `AnonHugePages`. The slots are one 16 GiB reservation, and T-0476's rule
(`dz_pages_map`: a reservation's first 4 MiB in small pages, huge pages past them) covered only
the first slot's start: every other slot had huge pages from its first byte, so an array of
100 KB took 2 MiB.

## What was done

A slot follows T-0476's rule as if it were a reservation of its own: before its first commit,
`grow_slot` makes its first 4 MiB small pages (`SCOPE_SLOT_SMALL`), through a new native,
`pages_small` (`madvise(MADV_NOHUGEPAGE)` where it is defined; nothing on Windows or macOS,
which give a process no huge pages unasked). An array past 4 MiB still gets huge pages past
them, which `json` gains from (T-0476).

**`ecs_frames`, Linux, `tools/bench_ecs_frames.py --runs 10`, against the `dz` before:**

| World | Snapshot | Before | After |
|---|---|---|---|
| alone | fresh | 1.205 ms, 39.2 MiB | 1.147 ms, 10.4 MiB |
| alone | kept | 1.159 ms, 37.2 MiB | 1.129 ms, 9.2 MiB |
| buffered | fresh | 1.189 ms, 39.0 MiB | 1.122 ms, 12.0 MiB |
| buffered | kept | 1.178 ms, 38.7 MiB | 1.111 ms, 10.6 MiB |
| lent | fresh | 1.119 ms, 11.1 MiB | 1.110 ms, 11.1 MiB |

The time was the huge pages too: zeroing 2 MiB for each array. A world in an ordinary region
now costs what one in the shared region does.

**The rest of the suite**, 7 alternating runs: memory the same or lower (`frame_systems` 22.5 to
21.0 MiB), time within noise, but for `json`, 3.8% slower (124.3 to 129.1 ms over 15 runs): about
3,000 more page faults, 12 MiB of its arrays' first 4 MiB in small pages, some 5 ms once a run,
not a cost that recurs. A 2 MiB prefix was tried: `json` paid 1,500 faults instead, but a world
whose arrays are between 2 and 4 MiB held more again (120,000 units, `alone`: 21.3 MiB against
17.7 with 4 MiB), so 4 MiB stays, the same rule as a reservation's.

No test: whether a page is huge depends on the host's kernel setting, which a test must not
depend on (CLAUDE.md). `ecs_frames` at 10,000 units, `alone`, shows it on a machine with
transparent huge pages on: about 3.5 MiB, not 32.

## Where the code is

| Piece | Location |
|---|---|
| A slot's first commit, its first 4 MiB made small | `crates/dz_project/src/std/memory/scope_pool.dz`: `grow_slot`, `SCOPE_SLOT_SMALL` |
| The native | `crates/dz_c/src/runtime.rs`: `dz_native_pages_small`; declared in `std/memory/checking.dz` |
| A reservation's first 4 MiB (T-0476) | `runtime.rs`: `dz_pages_map` |
| The rule, per system | `docs/memory.md` section 8 |
| The measurement | `tests/bench_programs/ecs_frames`; `tools/bench_ecs_frames.py` |
