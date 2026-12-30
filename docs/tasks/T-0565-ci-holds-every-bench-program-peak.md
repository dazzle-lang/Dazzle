---
id: T-0565
title: CI holds every bench program's peak memory and page faults, on each OS
milestone: M22
status: open
kind: feature
area: memory
---

Asked for by the user on 2026-12-11, after T-0480: changes to where memory goes kept making
one program better and another worse, found days later. Examples: T-0522's search cost `json`
2% (T-0547), its slots took 2 MiB for every array on Linux (T-0551), and T-0550 went
unmeasured until a session happened to run `tools/bench_ab.py`. The gate shows a cost only to
whoever runs it, on the system they run it on, and Windows, the main target, is where it was
run least.

## What was built

`tools/bench_pins.py` builds every program of `tests/bench_programs` that has a C++ half, and
`ecs_frames` in each of its forms, `--release` with the C compiler named. It runs each three
times and holds the median peak memory and page faults to
`tests/bench_programs/pins/<system>-<cc>.txt`. A CI step runs it on every row of the test
matrix (linux gcc, macos clang, windows clang, msvc `cl /WX`), after `dz bench`.

- **Time is not held.** It moves several percent from run to run, more on a runner. Peak
  memory and faults hardly move: over dozens of runs on 2026-12-11, `json` gave 38,406 to
  38,409 faults and 149.1 MiB. Most of the costs found late showed in them.
- **A row fails either way.** A better number fails too, so the pins stay true. Otherwise
  a later change could fall back to the old number unseen. The tolerance is the larger of
  1 MiB and 1.5% for memory, and of 300 faults and 5%. T-0550 moved faults 19%; T-0551 moved
  peak 2 MiB.
- **A row with modes is pinned as a range.** `ecs_frames fresh buffered` faults about 63,000,
  87,000 or 112,000 times from run to run on Windows, for one binary and input (T-0564), and
  a single number failed a CI run in four. `--bless` writes `lo..hi` where its own runs
  spread past the tolerance, so bless with enough runs to see the modes: `--runs 9`.
- **Pins are made on their own system.** On a failure the tool prints the pin file with the
  moved rows as measured, to be committed once each is explained. A system with no pin file
  is measured over 9 runs: the file is printed with a warning and the step passes. That is
  how the Linux and macOS pins are made, from the first CI run that has the step.
- The step runs in PowerShell, since Git Bash turns the msvc row's `DZ_CFLAGS=/WX` into a path.

Checked on Windows (i5-13500): two runs against fresh pins passed with every row inside its
pin, with clang and with `cl /WX`. The `SCOPE_DISCARD`-off build from T-0480 failed it on
`words` (29,312 to 35,248 KiB, MEMORY WORSE, exit 1).

**Windows pins are shared by different machines, and `short_threads`' faults differ between them.**
The first CI run with the step on Windows (459ff89a) failed both Windows rows on
`short_threads` alone (FAULTS BETTER). It starts 20,000 threads one after another, and what
each costs in faults depends on the machine. Each machine's runs agree to 0.2%, and both
compilers give the same: the i5-13500 the pins were made on 79,514, CI's Windows runner 75,393
(clang) and 75,362 (cl), an i7-7700 71,495 (clang) and 71,625 (cl). The i7-7700 gives
71,568 with the `dz` of c6775f16 as well, where the pins were last made, so no commit moved it.
Its pin is the range of the three machines, `71460..79514` (clang) and `71537..79509` (cl),
which a move the size of T-0550's 19% still leaves. Peak varies by machine as well, though
less: CI's Windows runner is 0.3 to 0.4 MiB below every pin and the i7-7700 0.7 to 0.9 MiB,
all inside the 1 MiB tolerance.

**A row with two sizes is pinned as the range CI covers, on 2026-12-30.** `ecs_frames kept buffered`
peaks at about 12,500 or 12,775 KiB under clang on CI, from one run to the next of one build, and was
pinned at 13,564, made on another machine. The lower size is 52 KiB past the tolerance, so the run on
5a61b88d, whose C for the bench programs is the same as before, failed as MEMORY BETTER when two of its
three runs were the lower. Every other row was then compared with the lowest and highest single run in
the logs of 36 clang and 19 cl jobs: three more fault counts of `ecs_frames` were within 25 of their
limit (`fresh alone` with both compilers, `kept alone`). Those rows are pinned as the range of the runs
since 52351518336, and the i5-13500 passes them with both compilers.

## Left to do

- Commit `linux-gcc.txt` and `macos-clang.txt` from the first CI run's log, then close this.
  Take them from a run that includes T-0564's fix: the runs on b71c992a measured
  `ecs_frames fresh buffered` on the heap, about 80,000 faults more than it makes now.

## Where the code is

| Piece | Where |
|---|---|
| The check | `tools/bench_pins.py`; `--bless` writes the pins |
| The pins | `tests/bench_programs/pins/<system>-<cc>.txt` |
| How a run is measured (peak, faults, on every system) | `tools/bench_frame_systems.py`: `run` |
| How a program is built and its forms | `tools/bench_programs.py` (`align_flags`, `program_flags`); `tools/bench_ab.py`: `forms` |
| The CI step | `.github/workflows/ci.yml`, "Peak memory and page faults" |
