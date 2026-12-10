---
id: T-0522
title: Freeing a big block in a region that has never ended gives its pages back each time, and a frame refaults them
milestone: M22
status: done
kind: feature
area: memory
---

**Found on 2026-12-09**, by an ECS benchmarked against Odin, Goose and Valk outside this
repository (60 000 units, 200 frames, Windows, i5-13500). **Done 2026-12-10.** The suspect
below was a small part: the discard was the cost of storing the lists, but the region was
leaking, 604 MiB committed in 200 frames, for three reasons found and fixed, in "Found and
fixed" at the end.

## What was measured

Each frame, a system builds a list of about 55 000 32-byte entries (about 1.8 MB) and two
smaller ones, and stores them in the world as resources with `set_resource`. That drops last
frame's lists. Timed over 200 frames, four runs each on an idle machine:

| World built | Building the big list | Storing them, dropping last frame's |
|---|---|---|
| on the heap (`Allocators::Global`, because it was lent: T-0521) | 136-145 ms | 21-30 ms |
| on the heap, the list given `reserve(70000)` first | 80-81 ms | 22-25 ms |
| in `main`'s region | 79-84 ms | 77-79 ms |

In the region the list grows as cheaply as with `reserve`, as slots promise (docs/memory.md
section 4). But dropping last frame's lists costs three times as much, about 55 ms more over
200 frames, so the frame is no faster than on the heap.

## The suspect

`ScopeArena::free` discards a freed block of `SCOPE_DISCARD` (256 KiB) or more, giving its
pages to the system, unless the region's site has ended before on the thread
(`ScopeArena::discard`, `ScopePool::seen`). That is meant for a region opened once, so it
does not hold every table it outgrew (docs/memory.md section 5). `main`'s region never ends,
so its site is never seen, and every big block it frees is discarded, however often the
program frees one. The next frame's lists take the hole (`take_spare`) and fault its pages
back in (`pages_reuse`). A block in a slot is given back with its pages kept
(`free_slot`, `give_slot`), so which of the frame's lists reach `discard` needs checking.

## To do

- Confirm it: count `pages_discard` and `pages_reuse` calls in the run, or the page faults,
  with and without the discard.
- If confirmed, tell a region that frees big blocks over and over from one that grew once.
  For example, count discards per region and stop after a few, or treat a block freed a
  second time in the same size class as recurring. The `words` result in docs/memory.md
  (37.6 to 31.3 MiB with the discard) must hold.
- A test in the shape of the program above: a world in `main`'s region, a system that
  builds a big list each frame and stores it there. It should hold the time, and the memory
  of the one-off case should stay where it is.

## Not reproduced on Linux (2026-12-09)

A program in the measured shape, at `master` after T-0523 (44bf43b5), Linux, i5-13500, never
discards: `dz_native_pages_discard` is never called (a breakpoint on it, debug build), and the
whole run takes about 1,770 page faults, where refaulting the list each frame would be some
86,000. The program: a `World` in `main`'s region holding a `TypeMap`; each of 200 frames
builds a `List<Entry>` of 55,000 32-byte entries and a `List<Small>` of about 3,000 and
`insert`s them, dropping last frame's. The same with `reserve(70000)` first, and with the list
a plain field of `World`, assigned: no discard either. A list that grows past `SCOPE_BIG`
moves to a slot, and a slot keeps its pages when freed (`free_slot`).

So what the ECS met is in something that program does and this one does not. The session
with `langbench/ecs` (the user's Windows PC) should first count `pages_discard` calls in its
Dazzle version with the world in `main`'s region, before changing anything: a breakpoint on
`dz_native_pages_discard` in a debug build, or the region's `m_discarded`. If there are none
there either, the cost is elsewhere (the drop of a `TypeMap` entry, say, or the heap), and
this task's suspect is wrong. T-0524's benchmark in that shape would show it on every
machine.

## Reproduced on Windows, in part (2026-12-10)

The langbench ECS at `master` 23bf11e0, Windows 11, i5-13500, clang, `--release`, Defender's
real-time protection off. Its world in `main`'s region (the copy with `lends` taken off, so
placement keeps it there), against the same program with the discard turned off in a local
`dz` (`discard` returning `false` at once) and against one that refills a kept list. Page
faults are the process's whole run (`GetProcessMemoryInfo`); `set` is the time
`set_resource` takes to store each frame's lists and drop last frame's, over 200 frames:

| Build | Page faults | scan | set |
|---|---:|---:|---:|
| world on the heap (lent, as published) | 180,000 | 148-163 ms | 19-22 ms |
| world in `main`'s region | 135,700 | 76-84 ms | 77-82 ms |
| the same, discard off | 111,200 | 82-83 ms | 1 ms |
| a kept list, cleared and refilled | 34,500-37,300 | 40-44 ms | 6-7 ms |

So on Windows the discard happens: it is the whole of `set`'s 80 ms
(`DiscardVirtualMemory` on each freed 2 MB block), and about 25,000 of the faults. It was
not counted directly; turning it off is what shows it. It is **not** all of the cost: with
it off the region still takes some 76,000 more faults than the kept list, about 380 pages a
frame, and scan twice its time. Something in the region path faults a list's pages in again
each frame besides the discard: whether the list reaches a slot, whether a freed slot's pages
stay committed on Windows, or the doubling's earlier blocks, is the next thing to look at,
with a fault count per step of `grow_to`.

## Found and fixed (2026-12-10)

The ECS with its world in `main`'s region (`lends` taken off), probed with markers on each
big-block path of `ScopeArena`. Its peak commit was 604 MiB against the heap's 35: the
discard hid a leak from the working set. Three causes, each fixed:

1. **Too few slots.** A thread had 8 slots of 1 GiB, sized by the benchmarks, which hold 3
   big arrays at once. The ECS's world holds about thirty for the whole run (each storage's
   values, entities and index pass 64 KiB at 55,000 entities), so every list its systems
   built after them found no slot (888 times) and doubled by bumping, leaving holes. Now 64
   slots of 256 MiB (`SCOPE_SLOTS`, `SCOPE_SLOT`), 16 GiB, what the stack reserves; 64 is
   what `m_slot_held` holds, and the biggest array any benchmark held, 128 MiB, fits.
2. **Holes looked for too narrowly.** `take_spare` looked at the head of the class below a
   size only, and never above: a 480 KB list built each frame bumped fresh beside a 1.9 MB
   hole. It now walks 8 blocks of the class below (`SCOPE_SPARE_WALK`) and, for a block of
   16 KiB or more, up to 2 classes above (`SCOPE_SPARE_UP`).
3. **Lists grown in place in a long-lived chunk.** The world's region could not grow on the
   stack while a system's region was open above it (T-0494), so it took heap chunks, each
   twice the last. A list built at the top of one grew in place into its free room, to
   megabytes, and was freed in the middle, where the next frame's list, bumped at the new
   top, never went: the chunks doubled to 165 MiB. Now a big array growing past
   `SCOPE_BIG` in a region whose site has not ended before moves to a slot even where it
   could grow in place (`realloc`); a region that recurs still grows it in place, since it
   takes its whole chunk back at its end.

And one cost the change made, fixed with it: a slot committed by at least doubling, so a 64
MiB list in a one-off region, which now goes to a slot, committed 128. A slot now commits
what its array needs, or a quarter more than it has (`grow_slot`).

The discard itself stays as it was. Stopping it once a region took a discarded hole back was
tried: a one-off map's smaller array takes the hole its last table's bigger one left, which
stopped the discard there and broke "a one-off map holds its last table" (64 MiB held, not
35). With the three fixes the ECS's big lists are in slots, and the discard is not reached.

**The ECS, Windows, clang, 200 frames** (world in `main`'s region, before and after; the
heap, as lending puts it, and the list kept and refilled, for comparison):

| Build | Page faults | Peak commit | Peak working set | scan | storing the lists | Whole run |
|---|---:|---:|---:|---:|---:|---:|
| on the heap (lent) | 181,000 | 35 MiB | 29 MiB | 134-154 ms | 21-28 ms | 0.668 s |
| in `main`'s region, before | 135,900 | 604 MiB | 86 MiB | 76-90 ms | 77-86 ms | |
| in `main`'s region, after | 22,000 | 93 MiB | 45 MiB | 48-56 ms | 1 ms | 0.500 s |
| a kept list, refilled (heap) | 35,000 | 29 MiB | 24 MiB | 40-46 ms | 6-9 ms | |

`tools/bench_memory.py` against the `dz` before, every program, Windows, clang: run time,
peak and page faults the same within noise (`short_threads` 2% in 9 runs, the heap's own
spread 3.5%); `frame_systems` 1.640 s and 1.638, `frame_temps` 0.231 and 0.231, `words`
30.6 MiB and 30.9.

The test: `tests/run/region_stack`, rule 10, "a long-lived region keeps a list rebuilt
every frame bounded": a 1.7 MiB snapshot pushed into a thread-long list from a function with
its own region open, last frame's removed, 200 frames. It grew 48 MiB with the `dz` before,
1 MiB now.

What is left for the ECS as published is T-0521: its world is lent, so it is on the heap,
where none of this applies.

## Where the code is

| Piece | Location |
|---|---|
| A freed block kept as a hole, or discarded | `crates/dz_project/src/std/memory/scope_arena.dz`: `free`, `discard`, `keep_spare` |
| Whether a site has ended before | `crates/dz_project/src/std/memory/scope_pool.dz`: `seen`, `ended`, `discarded` |
| A hole taken again, pages faulted back | `scope_arena.dz`: `take_spare`, `pages_reuse` |
| A slot freed with its pages kept | `scope_arena.dz`: `free_slot`; `scope_pool.dz`: `give_slot` |
| How many slots, how big, what one commits | `scope_pool.dz`: `SCOPE_SLOTS`, `SCOPE_SLOT`, `grow_slot` |
| A big array in a long-lived region moved to a slot | `scope_arena.dz`: `realloc`, before `resize_in_place` |
| The hole search | `scope_arena.dz`: `take_spare`; for a block of `SCOPE_LARGE` or more, `take_big_spare`, `SCOPE_SPARE_WALK`, `SCOPE_SPARE_UP` (T-0547) |
| The test | `tests/run/region_stack`: `world_of_lists`, `step` |
| The rules as written | `docs/memory.md` sections 3 to 5; D-0156 |
