---
id: T-0797
title: Dropping a `Box` or `Rc` is not safe when the value clears its own slot
milestone: M12
status: done
kind: bug
area: stdlib
---

From the audit of 2026-12-22, [AUD-14](../audit-2026-12-22.md#aud-14): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**The rule is settled**: D-0179 (2026-12-22).

## Where the code is

As of `7667dfba`:

- `weak.dz`, about line 32
- `box.dz`, about line 79
- `rc.dz`, about line 64

**Done** (2026-12-22, r323): by D-0179. `assign` in `crates/dz_c/src/lower.rs` copies the old value out, stores the new one and then drops the copy, where the old value's drop runs code of the program's (`drop_is_std_only`). `Box`'s and `Rc`'s `drop` take the pointer out of the handle first. `tests/run/hazards_drops_slot` is a child that empties and reads its own place through a `Box`, an `Rc`, an optional, a list and a plain field; before, it overflowed the stack.

**One line of D-0179 is not built, and is for the user to confirm**: an `Rc` "keeps its count at one until the value's drop has ended". The count still reaches zero before the value's `drop` runs, as §14.5 says and as C++ and Rust do. At one, a `Weak` the value holds to itself would give out a new `Rc` to a value whose `drop` is running, and one kept would point at freed memory. What the line was for, the count going below zero, cannot happen now that the handle is null first; the test keeps a `Weak` to itself and finds it null.

**Left**: `list.clear()` where an element's `drop` replaces that same list is not an assignment, and still frees what `clear` is using: T-0794 is to refuse it. A struct with `virtual` methods assigned through a reference keeps the old order, with T-0807.

Measured on Linux with `bench_ab.py --base d9790647`, so with T-0802's guard as well; clang, 5 runs a side. Not measured on Windows.

| program | ms before | ms after |  | MiB before | MiB after | faults before | faults after | changed |
|---|---|---|---|---|---|---|---|---|
| ecs | 132.9 | 132.0 | 0.993x | 1.9 | 2.0 | 135 | 135 |  |
| ecs_frames | 244.2 | 244.9 | 1.003x | 11.0 | 10.9 | 2537 | 2539 |  |
| ecs_frames fresh alone | 267.8 | 266.3 | 0.994x | 10.3 | 10.2 | 2291 | 2290 |  |
| ecs_frames kept lent | 262.3 | 264.1 | 1.007x | 9.7 | 9.6 | 2170 | 2167 |  |
| ecs_frames kept alone | 284.5 | 272.7 | 0.958x | 9.1 | 9.1 | 1998 | 1997 | time better |
| ecs_frames fresh buffered | 278.8 | 276.7 | 0.992x | 10.5 | 10.5 | 2363 | 2365 |  |
| ecs_frames kept buffered | 281.4 | 275.2 | 0.978x | 10.5 | 10.5 | 2348 | 2348 |  |
| expr | 108.9 | 108.5 | 0.996x | 86.5 | 86.5 | 3258 | 3257 |  |
| nbody | 357.1 | 361.6 | 1.013x | 2.2 | 2.1 | 247 | 246 |  |

The same C from both compilers, so not timed: astar, double_buffer, frame, frame_systems, frame_temps, generics, json, load_once, parse_then_build, raytrace, short_threads, words.

No program is worse; twelve of sixteen compile to the same C.
