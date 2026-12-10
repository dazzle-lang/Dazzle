---
id: T-0536
title: A benchmark that holds a frame loop's natural form to its hand-tuned one, so what placement costs shows
milestone: M15
status: done
kind: feature
area: bench
---

**Asked for by the user, 2026-12-10**, after T-0521 and T-0522: "we need to add a benchmark to
the language that is able to capture these issues we've been solving, because the current
ones we have don't do it."

## Why the suite missed them

An ECS written outside this repository ran 1.6 times Goose's time (T-0525). Most of the gap was
memory: a world lent to a `parallel` block on the heap, with a 2 MB list made fresh each frame
and faulted in fresh each frame (T-0521), and the same list in `main`'s region discarded and
faulted back (T-0522). `ecs_frames` (T-0524) was written to have exactly that shape, and still
showed nothing:

- **It is judged against C++ and Rust, which pay the same.** Their halves are written the
  obvious way, a fresh `std::vector` or `Vec` each frame, so they take the same fresh pages
  Dazzle's heap did, and Dazzle ran 0.70x C++'s time. Goose showed the gap because it allows
  only the fast form: lists kept in the world, cleared and refilled.
- **Page faults are recorded, never judged.** `tools/bench_memory.py` prints them beside the
  time, with nothing that says how many a frame loop should take.
- **Where it was run hid it.** glibc keeps a freed big block for the next `malloc`, so on Linux
  the heap's fresh list costs little; Windows gives it back and faults a new one in.
- **One form of the world.** The world was always lent, so the case where it is not, in a
  region that never ends (T-0522), was in no benchmark at all.

## What was built

The measure is the program against itself, written the way a user writes it and the way
someone tuning it would. When placement and the runtime are right the two cost the same, on
any system, whatever C++ does.

- **`ecs_frames` has four forms**, chosen by two more arguments, all printing one checksum:
  the snapshot `fresh` (built each frame and stored, as before) or `kept` (taken out of the
  world, cleared, refilled and put back); and the world `lent` (stepped by its systems, which
  lend it to a `parallel` block, so in a shared region) or `alone` (the same systems called
  in turn, nothing lent, so in a function's region for the whole run). With no extra
  arguments it is the form it was, so its C++ and Rust halves and its history still compare.
- **`tools/bench_ecs_frames.py`** builds it with regions on, with them off (the heap, which
  is what 0.4 did with a lent world), and with an older `dz` if given, runs every form of
  every build alternately, and reports each cell's time and page faults a frame. Then, for
  each build and world, what `fresh` costs over `kept`: the time ratio and the extra page
  faults a frame, marked past 1.10 or 100.

## It catches them (2026-12-10)

Run full size on Windows (i5-13500, clang 21, 60,000 units, 200 frames, median of 10), with
`before` the `dz` of `23bf11e0`, before T-0522 and T-0521:

| Build | World | `fresh` over `kept` | Page faults a frame more | |
|---|---|---:|---:|---|
| heap | lent | 1.19x | 301 | pays for it |
| heap | alone | 1.20x | 302 | pays for it |
| before | lent | 1.22x | 301 | pays for it |
| before | alone | 1.31x | 299 | pays for it |
| regions | lent | 1.03x | 2 | even |
| regions | alone | 0.99x | 2 | even |

Before, a lent world was on the heap and paid as the heap does (T-0521), and a world in a
region that never ends paid more (T-0522); now both are even with the hand-tuned form. The
heap rows say what a fresh 1.2 MB list a frame costs when nothing keeps it: about 300 page
faults a frame here. A change that sends a lent world back to the heap, or breaks how a
long-lived region keeps a rebuilt list, shows as a "pays for it" row.

Not built: running it in CI or holding a number to it. Its time is a whole run, so the noise
of a shared runner is as large as the effect on Linux, where glibc's heap keeps a freed big
block; the page faults are steadier, and a test of them is for when the suite measures faults
anywhere.

## Where the code is

| Piece | Location |
|---|---|
| The program and its forms | `tests/bench_programs/ecs_frames/src/main.dz`: `run_lent`, `run_alone`, `snapshot`, `snapshot_kept`, `physics`, `physics_alone` |
| The tool | `tools/bench_ecs_frames.py`, reusing `bench_memory.py`'s `build`, `run` and `measure_helper` |
| What it is for, in the suite's README | `tests/bench_programs/README.md`, the `ecs_frames` row |
