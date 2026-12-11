---
id: T-0564
title: "ecs_frames' buffered form faults in its fresh snapshot every frame, in a region"
milestone: M22
status: open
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

## Where to look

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
| The buffered form | `tests/bench_programs/ecs_frames/src/main.dz`: `run_buffered`, `snapshot_buffered`, `apply`, `Commands::hold` |
| The alone form, which does not fault | the same file: `run_alone`, `snapshot` |
| Slots: `take_slot`, `grow_slot`, `trim_slots` | `crates/dz_project/src/std/memory/scope_pool.dz` |
| A big block moving to a slot in `realloc` | `crates/dz_project/src/std/memory/scope_arena.dz` |
| The benchmark | `tools/bench_ecs_frames.py`; `tools/bench_ab.py ecs_frames` runs the forms too |
