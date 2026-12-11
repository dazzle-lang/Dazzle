---
id: T-0564
title: "ecs_frames' buffered form faults in its fresh snapshot every frame, in a region"
milestone: M22
status: done
kind: bug
area: memory
---

Found on 2026-12-11 on Windows (i5-13500, clang 21.1, `--release`), while measuring T-0480's
thresholds and T-0550. `python tools/bench_ecs_frames.py --cc clang`, at b995f73c:

| Build | World | fresh | kept | fresh over kept | Page faults a frame more |
|---|---|---:|---:|---:|---:|
| regions | lent | 1.089 ms | 1.079 ms | 1.01x | 3 |
| regions | alone | 1.087 ms | 1.099 ms | 0.99x | 2 |
| regions | buffered | 1.356 ms | 1.031 ms | **1.31x** | **420** |
| heap | buffered | 1.317 ms | 1.065 ms | 1.24x | 323 |

With regions, the lent and alone forms build a fresh 60,000-entry snapshot each frame for
what refilling last frame's costs. The buffered form (T-0549) pays 420 more page faults a
frame for it, about 1.6 MiB, more than the heap does, and its fresh form runs slower with
regions than without them. The lists are then the size of `seen` (60,000 `Seen`s of 20 bytes,
1.25 MiB at 65,536 entries) and `counts` (8,192 `i32`s), so a fresh frame faults in about one
of each.

## What it is not

- **Not the heap.** `dz placements tests/bench_programs/ecs_frames` puts nothing of the buffered
  form on the heap since T-0550: the world, the systems' list and `Commands{…}` are in
  `run_buffered`'s region, and the lists `snapshot_buffered` builds are "home: where `cmds`
  lives" (`main.dz:267`). T-0550 took 20,000 faults off the 200 frames (540 a frame to 437);
  the rest was there before it.
- **Not the discard** (`SCOPE_DISCARD`, a one-off region giving a freed big block's pages
  back): a build with it off, the same faults (87,581 against 87,614).
- **Not the decay** (`SCOPE_DECAY`, trimming free slots after 16 low endings): a build with it
  off, the same faults (87,313 against 87,873).

## It has modes

The same binary with the same input does not fault the same each run. Fifteen runs on
2026-12-11 (clang, Windows): ten at about 87,500 faults (0.262–0.277 s), five at about
63,450 (0.252–0.256 s). In nine runs by `tools/bench_pins.py`, one went as high as 112,000,
with `cl` 110,600. Nothing else in the suite varies by more than a few faults. Something that
changes from run to run decides it, likely an address: ASLR moves where the slots and the
chunks are. That is the first lead: what in the slot or spare paths depends on an address
(alignment to a slot's size, a hash of a pointer, a page boundary), and why the low mode
still faults 300 pages a frame more than the kept form.

## What it was: the heap after all, through `take`

`dz placements` was right, and the C did not do what it said. A value placed "home: where
`cmds` lives" is built in the allocator `cmds` keeps, and `Commands` keeps none of its own,
so the lowering read the first part that does: `cmds->seen.m_allocator`. But `apply` hands the
lists to the world with `take(&mut cmds.seen)` and `take(&mut cmds.counts)`, and `take`
leaves its argument at its defaults, a `List` whose allocator is `Allocators::Global`. From the
second frame on, `snapshot_buffered` built both lists on the heap, every frame, while
`Commands` and its other lists were in `run_buffered`'s region. The modes were the Windows
heap's: how it gives a freed 1.25 MiB block back, and finds the next.

A part may come from a home that lives longer than its container's, never shorter (D-0097),
so every part's allocator is safe for the container's home, and the heap is the farthest of
them. `home_placement` (`dz_c`) now reads the container's parts in field order, up to four
(`HOME_PARTS`), and takes the first that is neither null nor the heap, else the first:
`cmds.gone` and `cmds.sides`, never taken, still name the region. A container that keeps an
allocator itself, every `std` container, has that one path, as before.

What is left is a design question, not this fix's: `take` resetting a field to the heap
moves the next value built through that field there, which is what `take` says (its result
is `in x@home`, and the default it leaves is the heap's) but rarely what a program in a
region means. A container whose every part was taken still reads the heap.

## Fixed, 2026-12-11

`python tools/bench_ecs_frames.py --cc clang`, Windows, after the fix:

| Build | World | fresh over kept | Page faults a frame more |
|---|---|---:|---:|
| regions | lent | 1.04x | 3 |
| regions | alone | 1.04x | 2 |
| regions | buffered | **0.99x** | **0** |
| heap | buffered | 1.20x | 298 |

`python tools/bench_ab.py`, HEAD (b71c992a) against the fix, clang, `--release`, median of 7
runs a side, Windows. One row moved, better in all three; every other within noise:

| program | ms before | ms after | | MiB before | MiB after | faults before | faults after |
|---|---:|---:|---|---:|---:|---:|---:|
| ecs_frames fresh buffered | 276.2 | 207.4 | 0.751x | 15.7 | 13.3 | 87,413 | 3,518 |
| ecs_frames kept buffered | 207.1 | 207.6 | 1.002x | 13.3 | 13.2 | 3,498 | 3,492 |
| ecs_frames fresh alone | 227.1 | 226.7 | 0.998x | 12.6 | 12.6 | 3,406 | 3,405 |
| frame_systems | 3177.8 | 3213.2 | 1.011x | 22.0 | 22.0 | 13,945 | 13,948 |
| json | 156.7 | 159.9 | 1.020x | 149.1 | 149.1 | 38,406 | 38,407 |
| words | 152.7 | 155.2 | 1.017x | 28.6 | 28.6 | 9,124 | 9,123 |

The pins (T-0565): `ecs_frames fresh buffered`, a range of 63,437 to 111,991 faults before,
is now one value, 13,676 KiB and 3,518 faults with clang, 13,668 and 3,519 with `cl`. The
Linux and macOS pins are made by their CI runs after this lands, so this is not measured
there yet. `dz_flow`'s `what_the_corpus_sends_out_of_a_region_is_pinned` does not change:
placement decides the same; only the C reaching the home does.

`crates/dz/tests/run.rs`: `a_home_is_read_through_every_part_of_its_container` checks
`snapshot_buffered`'s C reads all four of `Commands`' parts.

## The leads it was opened with

The alone form does the same work in the same kind of region (`run_alone`'s, also one-off):
`snapshot` builds `seen` and `counts` and `set_resource` replaces last frame's. What differs
in the buffered form:

- the lists are built in `cmds`, then moved into the world by `apply`, a separate call after
  the system returns, so last frame's are freed after this frame's are built, not inside the
  call that builds them;
- `snapshot_buffered` is called through a function value from a list (`systems[i]`);
- `hold` drops `cmds`' empty lists and assigns new ones through a `sends`.

The `seen` list grows past `SCOPE_BIG` and moves to a slot. A free slot keeps its pages for
the next array (`take_slot`; `docs/memory.md` section 4), so a fresh list should take last
frame's slot without a fault. Whether it does is the first thing to check: which slot each
frame's `seen` takes, and whether that slot's pages are still committed.

## Where the code is

| Piece | Where |
|---|---|
| How the C reaches a container's home (the fix) | `crates/dz_c/src/lower.rs`: `home_placement`, `HOME_PARTS` |
| The paths to an allocator a type keeps | `crates/dz_flow/src/placement.rs`: `home_path`, `home_paths` |
| `take`, which leaves a field on the heap | `crates/dz_project/src/std/` (`take`, `replace`) |
| The test | `crates/dz/tests/run.rs`: `a_home_is_read_through_every_part_of_its_container` |
| The buffered form | `tests/bench_programs/ecs_frames/src/main.dz`: `run_buffered`, `snapshot_buffered`, `apply`, `Commands::hold` |
| The alone form, which does not fault | the same file: `run_alone`, `snapshot` |
| Slots: `take_slot`, `grow_slot`, `trim_slots` | `crates/dz_project/src/std/memory/scope_pool.dz` |
| A big block moving to a slot in `realloc` | `crates/dz_project/src/std/memory/scope_arena.dz` |
| The benchmark | `tools/bench_ecs_frames.py`; `tools/bench_ab.py ecs_frames` runs the forms too |
