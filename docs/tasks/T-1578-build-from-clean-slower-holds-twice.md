---
id: T-1578
title: A build from clean is slower and holds twice the memory since 0.5
milestone: M22
status: open
kind: bug
area: build
filed: 2026-12-30
---

The benchmark suite run with the 0.6.0 release (2026-12-30, `tests/bench_programs/HISTORY.md`
at 0fd3a876) finds the programs as fast as 0.5's and their builds dearer. Mean over the
sixteen programs, Linux, against the run at 9ca65cae that stands for 0.5; the C++ halves
build within 2% of what they did:

| Build | Time | Most memory held at once |
|---|---:|---:|
| debug, the bundled TCC, from clean | 127 → 160 ms | 75 → 170 MiB |
| debug, the bundled TCC, one-line change | 115 → 124 ms | 73 → 149 MiB |
| release, clang, from clean | 528 → 576 ms | 173 → 259 MiB |
| release, clang, one-line change | 156 → 157 ms | 137 → 211 MiB |
| release, gcc, from clean | 741 → 808 ms | 149 → 246 MiB |

By phase (`dz build --timings`), the TCC's build from clean:

| Phase | 0.5 | 0.6 |
|---|---:|---:|
| emit C | 31 ms | 50 ms |
| ownership | 4 ms | 11 ms |
| placement | 7 ms | 10 ms |
| C compiler | 8 ms | 14 ms |
| link | 5 ms | 7 ms |
| instantiate generics | 11 ms | 9 ms |

In release the link is the other part: 286 → 310 ms with clang, 539 → 585 ms with gcc.
After a one-line change, `emit C` is faster than in 0.5 (20 → 16 ms).

It is the compiler and not the machine or how the release is built. In one sitting, taking
turns, seven debug builds from clean each with clang; the memory is the largest process's:

| Program | 0.5.0 release | 0.6.0 release | 0.6.0 without mimalloc |
|---|---:|---:|---:|
| astar | 129 ms, 78 MiB | 148 ms, 175 MiB | 193 ms, 111 MiB |
| json | 144 ms, 81 MiB | 163 ms, 171 MiB | 214 ms, 116 MiB |
| load_once | 118 ms, 74 MiB | 136 ms, 162 MiB | 179 ms, 106 MiB |

So the memory is two things: about 60 MiB is mimalloc (T-0775), which takes a quarter off
the time, and about 35 MiB is what 0.6 added to the compiler. Neither was looked into further.

## What to do

- Find which commits between 9ca65cae and `v0.6.0` moved `emit C` from clean and the 35 MiB:
  build `dz` at a few of them and time `dz build` of `load_once`, the smallest, from clean.
- See whether mimalloc can hold less for the same time (its options, or dropping an
  analysis once emitting the C no longer needs it). Its gain was measured on Windows, so a
  change to it is measured there too.
- See what the release link compiles that it did not: T-0484 is the same question for 0.4.

## Where the code is

| What | Where |
|---|---|
| The allocator | `crates/dz/src/main.rs`, `ALLOC` |
| Build time and memory, per program | `tools/bench_programs.py`, `tools/build_memory.py` |
| The run of 0.5 | `tests/bench_programs/latest.json` |
| The run of 0.6 | the website's `src/data/benchmarks/2026-12-30-0fd3a87.json` |
