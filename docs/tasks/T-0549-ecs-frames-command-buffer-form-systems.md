---
id: T-0549
title: "ecs_frames: a command-buffer form, systems that never grow the world they are lent"
milestone: M22
status: done
kind: feature
area: threads
---

**Done on 2026-12-10.** T-0541 asks how a world lent to systems that only write it could stay
out of the shared region. The user's way, without changing the language: systems that never
kill the world, which ask a command buffer instead, flushed afterwards (2026-12-10: "the
systems no longer can kill the world… when we need to add a new component or entity, we use
a commandbuffer, we append to it and then we flush it"). This is that, in the program T-0541
measured the shape with, to see what it buys before the langbench ECS is changed.

## What was done

`tests/bench_programs/ecs_frames` has a third world form, `buffered` (its fourth argument):

- Its systems are `fn(w: &mut World, cmds: &mut Commands) kills cmds lends w`: they may write
  the world in place but not grow it, so the checker refuses any that does (DZ0425).
  `physics`, `combat` and `present` said `kills w` without killing it, to fit the stored type;
  they say nothing now, and still fit the lent form's type.
- What changed the world's shape is asked of `Commands`: the frame's snapshot and crowd, and
  the dead and old to replace. The buffer is beside the world, not in it, since a buffer the
  world held would be the world grown.
- `apply`, which carries it out, is called after each system by `run_buffered`, where the
  world is made, not by a function that also lends the world. Placement reads signatures, and
  one function that lends the world and grows it is `kills w lends w`, the shared region again
  (T-0541's table). Applied after each system, the order is the original's and so is the
  checksum.
- Two things placement needed, both found with `dz placements --heap` (T-0548): the fresh lists
  are handed to the buffer by a method whose `sends` says so (`Commands::hold`), since assigned
  to its fields they were on the heap; and a container lent through a function value lost what
  was stored into it to the heap, which was a stale rule in the compiler (T-0550).

`dz placements --heap` on it lists only `run_lent`'s world now: the buffered form's world, buffer
and lists are all in `run_buffered`'s region. Every form prints the same checksum, held by
`whole_program_benchmarks_agree_with_their_cpp_halves` through the new `forms_args.txt`, and
`tools/bench_ecs_frames.py` measures `buffered` beside `lent` and `alone`.

## What it buys, on Linux

`tools/bench_ecs_frames.py --runs 10`, Linux, Ryzen 7 H 255, clang 19, 60,000 units, 200 frames,
with T-0550:

| Build | World | Snapshot | Per frame | Page faults a frame | Peak |
|---|---|---|---:|---:|---:|
| regions | lent | fresh | 1.120 ms | 13 | 11.1 MiB |
| regions | lent | kept | 1.092 ms | 11 | 9.7 MiB |
| regions | alone | fresh | 1.202 ms | 2 | 39.2 MiB |
| regions | alone | kept | 1.159 ms | 2 | 37.1 MiB |
| regions | buffered | fresh | 1.194 ms | 9 | 39.9 MiB |
| regions | buffered | kept | 1.183 ms | 3 | 39.4 MiB |
| heap | lent | fresh | 1.141 ms | 14 | 10.0 MiB |
| heap | buffered | fresh | 1.089 ms | 14 | 10.0 MiB |

So the command buffer does what it is for: the world leaves the shared region, and costs what
the world in an ordinary region does (`alone`). But on this machine an ordinary region is not
cheaper than the shared one here: 6% slower a frame and 28 MiB more. That 28 MiB is fixed, not a
leak (flat from 1 to 400 frames) and not the world's size (32.6 MiB at 10,000 units, 35.5 at
120,000): it is transparent huge pages in the slots the world's arrays move to, which is
T-0551, Linux only.

**Since T-0551** (the same day) an ordinary region costs what the shared one does here: with
small pages for each slot's first 4 MiB, `buffered` runs 1.122 ms a frame and peaks at 12.0
MiB, `lent` 1.110 ms and 11.1 MiB, `alone` 1.147 ms and 10.4 MiB.

**Windows, the main target, is not measured yet.** It has no transparent huge pages, and its
heap faults a fresh big block every frame, so the comparison may come out differently there.
`python tools/bench_ecs_frames.py` on Windows measures it. Whether T-0541 is still wanted turned on
that, and on T-0551: it was closed with no change on 2026-12-11 (D-0163), and reopens if
Windows shows `lent` costing more than `buffered`.

## Where the code is

| Piece | Location |
|---|---|
| The form, its buffer and `apply` | `tests/bench_programs/ecs_frames/src/main.dz`: `Commands`, `*_buffered`, `apply`, `run_buffered` |
| Every form against the default | `tests/bench_programs/ecs_frames/forms_args.txt`; `crates/dz/tests/run.rs`: `whole_program_benchmarks_agree_with_their_cpp_halves` |
| The measurement | `tools/bench_ecs_frames.py` (`WORLDS`) |
| The design it tries | T-0541 |
