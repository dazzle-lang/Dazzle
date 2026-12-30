---
id: T-1578
title: A build from clean is slower and holds twice the memory since 0.5
milestone: M22
status: done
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

## Found (2026-12-30)

Twelve compilers between 9ca65cae and `v0.6.0`, built by one recipe and run in turn on
`load_once`, the smallest program. No one commit did it: the time follows how much C is
written for `std`, whose every function is lowered again in every build from clean, though
its object comes from the per-user cache.

| | 9ca65cae | 1249cef5 (12-22) | fc131d90 (mimalloc) | f7910dd8 (12-25) | `v0.6.0` | be6abe1f |
|---|---:|---:|---:|---:|---:|---:|
| C written, KiB | 999 | 1867 | 1867 | 2809 | 2805 | 2963 |
| emit C, ms | 28 | 42 | 37 | 50 | 50 | 51 |
| whole build, ms | 112 | 141 | 111 | 145 | 151 | 138 |
| `dz`'s peak, MiB | 69 | 84 | 126 | 156 | 154 | 185 |

- **The text**: T-0739 (r298) wrote the `#line` again before each C statement, path and all.
  Two in three of `std.c`'s 9,839 repeated the one before, and they were half the file.
- **`std` itself**: 527 functions in `std.c` became 772 (867 now): the maths, the files, and
  the profiler's tables, whose five `sort_by`s are 159 KiB, an eighth of `std`'s C.
- **The stack a debug panic prints** (T-0577): a frame and its line in each function.
- **The memory is mostly huge pages.** mimalloc takes its memory in large aligned blocks,
  which Linux backs with 2 MiB pages where `transparent_hugepage` is `always`, as on the
  Debian this was measured on. With them off (`MIMALLOC_ALLOW_THP=0`) `dz` peaks at 119 MiB, not 185, and
  the build takes 158 ms, not 138: the pages are faulted in one by one. It is memory bought
  for speed, so it stays. The rise since 0.6 is likely
  the checks that now run at once (T-1458, T-1501), whose tasks measured one; not looked into.
- **The release link** moved less than the suite's run said: with clang 239 ms at 9ca65cae
  and 244 at be6abe1f; with gcc 392, 429 at `v0.6.0` and 465, since GCC compiles all that is
  linked again.

## Done

- A body names its file in its first `#line` alone; the rest are `#line N`, which keeps the
  file (C11 §6.10.4). `load_once`'s C is 2,037 KiB, from 2,963, and its build from clean
  132 ms, from 138. The program is the same: gcc's executable byte for byte, and clang's
  machine code and debug lines.
- **`std` is lowered once for every program**, as its objects are compiled once. The first build
  that lowers the whole program leaves `std`'s pieces in the per-user cache,
  `c/std-pieces-<hash>/`, and the next, of any program, takes them; so do an edit that reaches
  every module, `dz test` and `dz bench`. `std_pieces.rs` says what the key holds and why.

Clean builds by the commit before and by this one, taking turns, each with a warm cache of its
own and the bundled TCC, on Linux; medians of 30 and of 15, with the machine in use:

| | Before | The first, which leaves the pieces | After |
|---|---:|---:|---:|
| `load_once`, whole build | 130 ms | 140 ms | 105 ms |
| emit C | 43 ms | 44 ms | 15 ms |
| placement, with the key | 7 ms | 9 ms | 10 ms |
| `ecs`, whole build | 249 ms | 250 ms | 215 ms |
| emit C | 64 ms | 62 ms | 33 ms |

Below 0.5's 112 ms, then, on `load_once`. The peak is what it was, 182 MiB: it is reached before
the C is written, and is the huge pages above. The first build pays about 10 ms, once for each `dz`,
kind of build and set of `std`'s flags. A file of pieces is 1 to 2 MiB.

**That the output is the same** was checked under `DZ_INCREMENTAL=verify`, which lowers the whole
program too and compares every file, over every program of `tests/run` and `tests/bench_programs`:
478 programs in each of a debug, a `--profile`, a `--track-memory` and a TCC `--release` build. No
file differed, and 467 to 469 of them took `std` from the cache; the rest were the first with their
key, seven of them. (Ten C++ libraries do not link with TCC in release, before this as after.)
`dz test` on `tests/run/tests` went from about 170 to 122 ms.

That found a bug older than this: a `--profile` build after an edit wrote another `dz_glue.c`
than a whole build. A timed drop is always in the glue, and one that nothing calls was written
only by a build that lowered the module that asked for it. It is not written now
(`Pieces::reached_by`). It was dead code, so no program behaved differently.

Not measured on Windows. What GCC's release link gained since 0.5 is T-1579.

## Where the code is

| What | Where |
|---|---|
| `#line`s in a body | `crates/dz_c/src/ir.rs`, `Anchor` |
| `std`'s pieces for every program | `crates/dz/src/std_pieces.rs`; chosen in `reuse.rs`, `Records::select` |
| What of a program `std`'s C depends on | `crates/dz_flow/src/release.rs`, `std_answers`; `crates/dz_c/src/lib.rs`, `inlined_always` |
| The last build's pieces | `crates/dz/src/reuse.rs`, `Records`; `crates/dz_c/src/pieces.rs` |
| The tests | `crates/dz/tests/std_pieces.rs` |
| The allocator | `crates/dz/src/main.rs`, `ALLOC` |
| Build time and memory, per program | `tools/bench_programs.py`, `tools/build_memory.py` |
| The run of 0.5 | `tests/bench_programs/latest.json` |
| The run of 0.6 | the website's `src/data/benchmarks/2026-12-30-0fd3a87.json` |
