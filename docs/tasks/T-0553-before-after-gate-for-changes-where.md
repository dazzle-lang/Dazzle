---
id: T-0553
title: "A before-and-after gate for changes to where memory goes: tools/bench_ab.py"
milestone: M22
status: done
kind: feature
area: memory
---

**Done on 2026-12-10.** Each change to the region allocator was measured on the program that
motivated it, on the machine it was made on, and what it cost the others turned up days later
by accident. T-0522's search for a freed block cost `json` 2% of its instructions, found by a
benchmark run asked for another reason (T-0547). Its slots took a 2 MiB huge page for every
array on Linux, found by measuring `ecs_frames`' forms (T-0551). Wall time on a 100 ms program
moves 2 to 4% between runs, so "within noise" passed both.

`tools/bench_ab.py` compares two `dz` compilers over every program of `tests/bench_programs`
with a C++ half. By default it compares the last commit with the working tree; a revision is
built in a worktree under `target/bench_ab/` and kept by its commit. It reports median and
fastest time, peak memory and minor page faults for each program, and with `--instructions`,
callgrind's count, which a busy machine does not move. It marks a time that moved more than 2%
in both median and fastest run, memory past half a MiB, faults past a tenth and 500, and
instructions past 0.5%. It exits 1 when the two compilers' programs print different checksums.
CLAUDE.md now says to run it before committing a change to `std/memory`, the pages natives or
placement, and to explain every row it marks worse in the task.

Checked against the compiler before T-0551 (5 runs): it marks `json` "time worse, faults
worse" (124.4 to 128.4 ms, 2,577 to 5,596 faults), what T-0551 did, and `nbody` unchanged. A
revision as the base built in 38 s and left no worktree. Windows uses `bench_frame_systems.run`
for the peak working set and faults; it has not been run there yet.

With one run a side, median and fastest are the same run, so a time mark means nothing; the
default is 7.

## Where the code is

| Piece | Location |
|---|---|
| The gate | `tools/bench_ab.py` |
| Building and running a program, the suite's flags | `tools/bench_programs.py`: `dz_build`, `build_measure`, `checksum_of` |
| Time, peak and faults on Windows | `tools/bench_frame_systems.py`: `run` |
| Faults on Linux and macOS | `tests/bench_programs/measure.cpp` |
| The rule | `CLAUDE.md`, Conventions |
