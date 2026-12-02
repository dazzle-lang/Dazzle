---
id: T-0201
title: A list in a region grows in place beside what is built into its home
milestone: M22
status: dropped
kind: feature
area: ownership
---

Left from [T-0200](T-0200-homes-built-sends-clauses-home-tie.md) stage 4, as a cost of
[D-0097](../decisions/D-0097-homes-ownership-that-travels-with-its.md)'s homes.

**Where the code is**

| Piece | Where |
|---|---|
| A list's growth, trying in place first | `List::move_to` in `std/collections/list.dz` |
| Growing in place, the last allocation only | `ScopeArena::resize_in_place` in `std/memory/scope_arena.dz` |
| The region arena's chunks and pool | `std/memory/scope_arena.dz`, `scope_pool.dz` |
| The frame loop it was measured on | D-0097, "A game's frame, measured" |
| A list's growth, doubling | `List::grow_to` in `std/collections/list.dz` |
| The test | `interleaved` in `tests/run/region_arena` |

**What it is.** A `List` in a region grows where it is only while its buffer is the region's
last allocation (`resize_in_place`). Since homes, a function lent a list builds what it
pushes in the list's home, so on D-0097's frame loop the strings `combat` and `render` make
sit between the event list's and the draw list's growths. Each doubling then allocates afresh
and moves every element, leaving the old buffer in the region until it ends.

**Why it matters.** It costs the frame loop about 3%: 0.56 s, where the same loop with
those strings on the heap and the lists alone in the region ran in 0.54 s (the heap: 0.61 s).
Any container filled with values built for it grows this way.

**What it would take**, one of:

- **A region gives a growing block room.** Allocations above a size, or a block that has
  grown once, go to a second bump area of the region (its other end of the chunk, or a chunk
  of its own), where values built between growths do not land.
- **A list reserves on its first growth in a region** more than doubling, as a frame-scoped
  list will be refilled to the same size: a cheaper guess, worse for memory.
- **The compiler sizes it.** Where placement sees a list filled by a loop of known length,
  it passes a capacity: narrow, but free at run time.

Measure each against the frame loop and `words`, `expr` and `astar`.

## Done (2026-12-02)

The second option, after measuring all three: **in a region, a list past four elements
grows fourfold** while its array stays under `SCOPE_LARGE`. On D-0097's loop, rebuilt, the
moves were small (the draw list grew in place until the HUD's first line, the others moved at
2 to 16 elements); the cost was the 47 growths a frame. A growth area at the chunk's other
end saved 0.4% with clang and nothing with g++; fourfold from the first growth or eightfold
cost `json` 4% and 9% more peak memory. Starting at four keeps short lists as they were.

Callgrind, `--release`, clang++ / g++: the frame loop 1,037.4 M / 1,171.5 M before, 977.9
M / 1,141.2 M after (with the lists reserved by hand, 988.4 M / 1,114.6 M); `words`,
`expr`, `astar` and `roguelike_frames` within 0.4%; `json`'s peak unchanged. Every peak in
`bench_regions.py` within 10% of the heap's and the loop rule flat. The compiler sizing a
list was not built: the pushes are in callees lent the list. `docs/log/m22-placement.md`
has every candidate's numbers.

**Dropped, 2026-12-02 (the user's call).** Growing fourfold only in a region made a list's
`capacity()` say whether it was placed in one, which §14.6 promises no program can tell.
Growing fourfold everywhere instead kept the promise but, measured with regions off, took
`json`'s peak from 165 to 219 MiB (+33%), since its tree's lists are on the heap; `words`,
`expr`, `generics` and the small programs were unchanged or a little smaller, and every
output the same. Neither was worth the frame loop's 5.7%, which `reserve` gets as well, as
the roguelike's path search does (11b6d28). `List` doubles everywhere, as before; the
`interleaved` test in `tests/run/region_arena` and the measurements in
`docs/log/m22-placement.md` stay, and so does T-0337, found on the way.
