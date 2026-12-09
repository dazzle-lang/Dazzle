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

## Where the code is

| Piece | Location |
|---|---|
| A freed block kept as a hole, or discarded | `crates/dz_project/src/std/memory/scope_arena.dz`: `free`, `discard`, `keep_spare` |
| Whether a site has ended before | `crates/dz_project/src/std/memory/scope_pool.dz`: `seen`, `ended`, `discarded` |
| A hole taken again, pages faulted back | `scope_arena.dz`: `take_spare`, `pages_reuse` |
| A slot freed with its pages kept | `scope_arena.dz`: `free_slot`; `scope_pool.dz`: `give_slot` |
| The rules as written | `docs/memory.md` sections 3 to 5; D-0156 |
