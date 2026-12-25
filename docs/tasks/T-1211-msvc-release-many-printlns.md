---
id: T-1211
title: `cl` takes nearly cubic time on a function with many `println!` in a release build
milestone: M12
status: open
kind: bug
area: codegen
filed: 2026-12-24
---

Found by the audit of valid programs, 2026-12-24 (VS-16). A `main` of 50 `println!`s took
`dz run --release --cc cl` 9 s, and one of 100 took 34 s; another 50, with more in each, took 29.5 s. Clang takes 3 to
6 s for 400 of them.

**The cause, measured** (2026-12-24). `Formatter::begin_arg` is `#[inline]`, so `__forceinline`, and brings in
`set_spec`, which is too and holds the loop that parses a spec: one copy of it per placeholder, all in one function.
`cl /O2` on the C of those 50 lines:

| what is forced inline | seconds |
|---|---|
| all, as now | 20.3 |
| all but the parser, split from `set_spec` | 3.9 |
| all but `begin_arg` | 0.4 |
| nothing | 0.7 |

The whole build of that program goes from 29.5 s to 7.2 s without the `#[inline]` on `begin_arg`.

**Taking it off is a trade, so it is not done.** Clang then calls it, as it did before 2026-11-29 (`docs/log/m22-placement.md`:
 that cost `astar` 15% more instructions and `frame` 10%). The bench suite with and without it, in the CPU cycles
the process used, since the machine was too busy for the time to mean anything (`bench_ab`'s own time moved by up to
54%), as after / before:

| program | clang, least of 7 | clang, median | `cl`, least of 7 | `cl`, median |
|---|---|---|---|---|
| `frame` | 1.149 | 1.125 | 0.876 | 0.819 |
| `double_buffer` | 1.066 | 1.058 | 1.005 | 1.003 |
| `double_buffer run` | 1.095 | 1.081 | 1.017 | 0.873 |
| `json` | 0.893 | 0.924 | 1.011 | 0.994 |
| `astar` | 0.974 | 0.985 | 1.014 | 0.994 |

`frame` and `double_buffer` again, 15 runs a side: 1.148 and 1.066 at the median, where one compiler against itself
gave 0.997 and 1.016. So under clang both get slower. The threaded programs (`ecs_frames`, `frame_temps`) moved both ways by more than the rest, and say nothing.

**What to do instead**, for the owner to choose:

1. **The compiler gives the spec already split** (recommended). The checker has parsed and checked it already
   (`check/format.rs`), so `begin_arg` can be given its width, side, base and precision as numbers: nothing is left to
   parse where it is inlined, for any compiler, and `set_spec` keeps its text for a program that calls it. No program
   should get slower, since clang folds the same parse to the same numbers today.
2. Take the `#[inline]` off and accept the cost above.
3. `#[inline]` as MSVC's plain `inline`: against D-0107, which says every call is inlined.

`tools/bench_ab.py --cc cl` was added to measure this.

## Where the code is

| What | Where |
|---|---|
| `begin_arg`, `set_spec` | `crates/dz_project/src/std/core/formatter.dz` |
| where the calls are made | `crates/dz_check/src/check/format.rs`, `formatter_call` |
| `DZ_INLINE` | `crates/dz_c/src/runtime/dz_rt.h` |
| comparing two compilers over the bench suite | `tools/bench_ab.py`, `tools/bench_programs.py` |
