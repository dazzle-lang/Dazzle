---
id: T-0522
title: Freeing a big block in a region that has never ended gives its pages back each time, and a frame refaults them
milestone: M22
status: open
kind: feature
area: memory
---

**Found on 2026-12-09**, by an ECS benchmarked against Odin, Goose and Valk outside this
repository (60 000 units, 200 frames, Windows, i5-13500). **The cause below is a suspect,
not yet proven.**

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

## Where the code is

| Piece | Location |
|---|---|
| A freed block kept as a hole, or discarded | `crates/dz_project/src/std/memory/scope_arena.dz`: `free`, `discard`, `keep_spare` |
| Whether a site has ended before | `crates/dz_project/src/std/memory/scope_pool.dz`: `seen`, `ended`, `discarded` |
| A hole taken again, pages faulted back | `scope_arena.dz`: `take_spare`, `pages_reuse` |
| A slot freed with its pages kept | `scope_arena.dz`: `free_slot`; `scope_pool.dz`: `give_slot` |
| The rules as written | `docs/memory.md` sections 3 to 5; D-0156 |
