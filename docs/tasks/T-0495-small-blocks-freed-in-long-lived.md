---
id: T-0495
title: "A value freed in a long-lived region is kept until it ends: a world of boxes leaks"
milestone: M22
status: done
kind: bug
area: runtime
---

Found while measuring T-0492. A block freed in a region is a hole (`docs/memory.md` section
5), and only a `realloc`, or an `alloc` of 16 KiB or more, takes a hole; a smaller `alloc`
never looks, so it stays a size test and a bump (invariant 5). In a region that ends every
frame that costs nothing. In a region that lives as long as the program, such as `main`'s,
which holds a game's world, every small value that comes and goes is kept until the end.

    struct Enemy { pub hp: i64  pub words: [6]u64 }

    fn frame(enemies: &mut List<Box<Enemy>>, i: i64) -> i64 kills enemies@items, enemies[*] {
        let mut scratch = List<i64>()
        scratch.push(i)
        enemies.remove(0)                    // one enemy dies
        enemies.push(Box(Enemy{ hp: i }))    // one is born, in `main`'s region
        return scratch.len() as i64
    }
    // main: 1,000 boxed enemies, then `frame` N times

| Frames | Regions on | Heap | 0.4 |
|---:|---:|---:|---:|
| 1,000,000 | 66 MiB | | 65 MiB |
| 4,000,000 | 253 MiB | 1.6 MiB | 253 MiB |

0.4 is the same, so this is not new; but it is unbounded, and it is a game's ordinary shape
(entities as boxes, nodes of a tree, a map's values that are replaced). `game_frames` does
not show it: its kill feed's strings come and go too, but a `String` is built by `realloc`,
which takes holes.

## Options

The user's call, since it changes section 5's rule that a small `alloc` never looks
(D-0156):

1. **A region found under another reuses its holes (recommended).** A region learns it is
   long-lived on a path that is already slow: a free while its chunk is not the top segment,
   or T-0494's heap chunk. It then sets its `m_cap` to 0, as the checking build does, so
   its `alloc`'s size test fails and every allocation goes to `alloc_slow`, which takes the
   head of the size class's holes before bumping. `alloc` stays a size test and a bump for
   every region; only one that outlives others pays a few nanoseconds an allocation, and its
   memory is bounded by what it holds at once. A frame's region never changes.
2. **Every `alloc` looks at the holes**: one load and test more on the bump path of every
   region (word 3 of its chunk), for all programs, to cover a case only long-lived regions
   have.
3. **The outermost region of a thread (`main`'s, a thread's entry function's) is the
   heap.** No runtime change, but a world kept in any other long-lived function (a `run`
   that `main` calls) still leaks.

To do, once chosen: the change, a `region_stack` rule (the program above: its peak at
1,000,000 frames within a few MiB of 1,000's), `docs/memory.md` sections 5 and 10, and
`tools/bench_memory.py` against the current build to see nothing else moves.

## Done (2026-12-09)

Three prototypes were measured on Linux and on Windows (the `proto/t0495` branch, now
deleted, with its script and both result files), on the box churn above at 4,000,000 frames,
`game_frames` at 5,000 and `bench_memory`'s region-heavy programs:

- **A**, a region found under another allocates each block from the heap: fixes the memory,
  but at the heap's speed, which on Windows is 0.72 s against 0.52 (the box churn), and it
  cost `expr` and `ecs` 4 to 6% on Linux.
- **B**, every `alloc` in a region with holes looks at them: fixes the memory at the
  regions' speed on both systems, but adds a test to `alloc`.
- **C**, `main`'s region on the heap: dropped, since a world kept in a function `main`
  calls (`boxrun`) still leaked, and it cost `expr` and `json`.

What made the size classes miss, found while prototyping: a 72-byte box freed goes in class
6 (64 bytes and up) and a 72-byte request looked only in class 7, whose every block fits, so
no hole was ever taken even where one was looked for.

Built, by the user's choice (2026-12-09): **B without its change to `alloc`**, measured as
B2 on Linux, where it matched B on every program. A small `alloc` looks at the holes only
when its chunk is full, on `alloc_slow`'s path, before the region grows; `alloc` stays a
size test and a bump (invariant 5). A hole's second word holds its size, doubled, plus the
discarded bit, and `take_spare` takes the head of the size's own class when it is big
enough. Linux, against base: the box churn 247.6 MiB to 1.9 (the heap's 1.8), 0.323 s to
0.308 (the heap's 0.305); `json` 171.1 to 169.1 MiB; every other program and
`game_frames`' p99 unchanged.

Test: `tests/run/region_stack` rule 9, "a long-lived region reuses the boxes it frees": 16
boxes replaced 400,000 times in a thread's entry function grow it 0 MiB, and 26 MiB before.

## Where the code is

| What | Where |
|---|---|
| `alloc`, `alloc_slow`, `free`, the hole table (`keep_spare`, `take_spare`) | `crates/dz_project/src/std/memory/scope_arena.dz` |
| The test | `tests/run/region_stack` (`world_of_boxes`, rule 9) |
| Whether a chunk is the top segment | `scope_pool.dz` (`extend`, `m_top_seg`) |
| The rules it changes | `docs/memory.md` sections 5 and 10 (invariant 5) |
