---
id: T-0566
title: take leaves x empty in its own home, not on the heap
milestone: M22
status: open
kind: feature
area: memory
---

**Decided by the user on 2026-12-11:** "it shouldn't move to the heap". `take(&mut x)` leaves
`x` at its defaults, as now, but built in `x`'s own home: a list in a region stays in that
region once taken, and what it grows next goes there too.

## Why

`take` is `let fresh: T; return replace(x, fresh)`, and a default built where nothing placed
it is the heap's (`Allocators::Global`, `List`'s `m_allocator` default). So `x` moves to the
heap halfway through its life, while the checker and `dz placements` still say its region.
D-0097 says a value's home follows from where it was placed, and it keeps it.

T-0564 found this in `ecs_frames`: `apply` takes `cmds.seen`, and the next frame's lists,
"home: where `cmds` lives", read the heap from it, 87,000 page faults over 200 frames. T-0564's
fix reads a container's home through all its parts, which works around it only while one part
was never taken. It does not help when:

- the container is itself the taken value: `let batch = take(&mut self.pending)`, then
  `self.pending.push(…)`, the double buffer (an event queue, a command list swapped each
  frame), everyday game code, and every frame of it on the heap;
- every part of a container was taken.

Safe by construction: the emptied `x` is in the home it already had, so nothing lives longer
than it did and the ties check has nothing new to prove. What a program means does not change,
only where `x`'s next growth goes.

## The plan

1. **A bench program for the double buffer**, which the suite lacks (`ecs_frames` no longer
   shows it after T-0564): a queue taken and refilled every frame, in a region that recurs
   and in one that lives the whole run (`main`'s).
2. **Place `take`'s default in `x`'s home**: `let fresh: T` in `take` gets the placement
   "home: where `x` lives", which placement already has (`Target::Home`, D-0097); or `take`
   passes `x`'s allocator to the default. Check `replace` and a moved-from local's reset too,
   and whether other `std` functions that leave a value at its defaults do the same.
3. **The risk**: in a region that lives the whole run, each frame's new list goes in that
   region instead of the heap. If the region does not reuse what earlier frames freed (holes,
   `docs/memory.md` section 5; an outer region growing on the heap, section 7), peak climbs
   where the heap stayed flat, which the rule of 2026-12-11 (`CLAUDE.md`, "What a change to
   memory may trade") counts as worse. If so, a bounded form: `x`'s home when it is a region
   that recurs, the heap otherwise; and say which in `docs/memory.md`.
4. **Measure**: `tools/bench_ab.py` and `tools/bench_pins.py`, the table here, every worse
   row explained or fixed; re-pin moved rows; read every line of `dz_flow`'s
   `what_the_corpus_sends_out_of_a_region_is_pinned` diff.
5. **Say it in the spec**: §6's paragraph on `take` and `replace` (D-0141) says `take` "leaves
   `x` at its defaults"; add "in `x`'s own home", with a note in D-0141. Where memory goes is
   not what a program means, so likely no §21 row; check with the user if unsure.

## Where the code is

| Piece | Where |
|---|---|
| `take`, `replace` | `crates/dz_project/src/std/core/take.dz`, `replace.dz` |
| `List`'s default allocator, the heap | `crates/dz_project/src/std/collections/list.dz`: `m_allocator: ^mut Allocator = Allocators::Global` |
| A default built with no placement gets the heap | `crates/dz_c/src/lib.rs`: `heap_placement_text`; `crates/dz_c/src/lower.rs`: `heap_placement`, `call_placement` |
| Placement in a container's home | `crates/dz_flow/src/placement.rs`: `Target::Home`, `home_path`, `home_paths` |
| How the C reaches a home (T-0564) | `crates/dz_c/src/lower.rs`: `home_placement` |
| The spec | `docs/spec/06-value-semantics-ownership-copy.md`, the paragraph on `take` and `replace`; `docs/decisions/D-0141-take-replace-optional-none-through-reference.md` |
