---
id: T-1632
title: A shared region many threads grow has lanes of its own
milestone: none
status: done
kind: feature
area: std
filed: 2027-01-01
---

`docs/memory.md` section 11 said that lanes, one for each thread, wait "for when a contended program shows the lock costs". This one does: twenty parts of a `parallel for`, each pass of
which makes a temporary list, and one in eight of which keeps a `String` in its part's list. The region's one lock was waited for 478,342 times.

Two things came of it.

- **Lanes.** Once threads have waited 64 times for the lock, the region makes 32 lanes, and a thread's small blocks are from the one its number picks, with a lock, chunks and freed blocks of its own.
  A block goes to the lane of the thread that frees it, and a lane that has a batch of 8 KiB too much of one size gives it to the others. A region nobody waits for has none, and takes the same path as before.
  Big blocks still share the region's lock, and the heap is asked for one with no lock held.
- **Freed blocks no longer wear down.** A freed block was given to a smaller request and then freed as that smaller size, and a block grown where it was left nothing that was asked for again. A program whose
  threads remade their names each round held 228 MiB after 3,000 rounds and kept growing. Each class is of one size now, and a kept block is taken before the last one is grown. It
  holds 1 MiB after 27,000 rounds.

| ms, whole program, median of 7 | keeps one name in eight | keeps none |
|---|---:|---:|
| one lock | 1,613 | 182 |
| lanes | 278 | 185 |
| `DZ_REGIONS=0`, the heap | 682 | |
| Rust | 726 | |
| C++ | 1,211 | |

**Measured on Windows** (i5-13500, clang, `--release`). `bench_ab.py` at 7 runs a side marked `ecs` 1.031x, `expr` 1.043x and `parse_then_build` 1.083x. None of the three repeated: 21 runs gave 0.996, 0.998 and 1.006,
and 25 runs of the same binaries on the fast cores 0.996, 0.993 and 0.997, where one binary against itself gives 0.998 to 1.000. The forms of `ecs_frames`, whose world is in a
shared region, are between 0.992 and 1.005 there, `frame_systems` 1.003, `short_threads` 0.990, `json` 1.003, `load_once` 0.995. Its peak is 0.5 MiB less in `ecs_frames`, and every row of `bench_pins.py` is within its pin. **Speed on Linux and macOS was not
measured.**

How many lanes there are, and when they are made, is a choice and not the best of several tried.

Tests: `tests/run/shared_lanes`, where blocks go from lane to lane, and `a_contended_shared_region_has_lanes` (`dz/tests/profile.rs`), which holds how often its threads wait.

| What | Where |
|---|---|
| one lane, and the batches lanes give one another | `crates/dz_project/src/std/memory/shared_lane.dz` |
| when there are lanes, and big blocks | `crates/dz_project/src/std/memory/shared_arena.dz` |
| a lock that says whether it was waited for, and a thread's number | `dz_native_mutex_lock_waited`, `dz_native_thread_number`, `crates/dz_c/src/runtime/threads.c` |
