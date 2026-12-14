---
id: T-0651
title: Owner arenas beyond the one case built: containers of owning values emptied all at once
milestone: M22
status: open
kind: feature
area: ownership
---

**The gap.** Spec §14.6's table says the contents of a container emptied only all at once go
in an arena that container owns, reset when it is cleared. §14.6's last rules say how far
that is built: a private `List` field of owning values that its struct only reads, pushes to
and clears, filled by a caller in the struct's own module through a local
([T-0120](T-0120-owner-arenas-for-containers-cleared-all.md)). A speed cost, never a safety
one, and only for elements that own memory (a `String` over 15 bytes, a `List`, a `Box`) in
a container that outlives the frame and is refilled and cleared again and again.

**No real program in the repository hits it (2026-12-14).** The one program that refills and
clears owning elements every frame, `tests/bench_programs/frame`, was written for T-0120 and
is the case that is built. So by the user's test, a concrete program first, nothing here is
asking to be built yet.

## What an uncovered case costs

It is not always the heap. A probe (a throwaway program, `dz placements` at 36800674) gave:

| How the element gets in | Placed |
|---|---|
| built and pushed in a loop straight into a local, cleared each pass | heap: "stored in `local` on every pass of a loop" |
| the same into a `pub` field of a local struct, from outside the struct | heap, the same reason |
| built in the struct's own method and pushed there (private or `pub` field, `List` or `HashMap`) | home: where the field's container keeps memory |
| pushed by a function the container is lent to | home, the same |

A home is read at run time (D-0097), so those elements are a `malloc` each only where the
container itself is on the heap. Where it is in a region, as in the probe's `main`, they are
in that region. Not measured: what a region holds after many refills through a home.

## Evidence: the containers in the programs

`dz placements` (with `--heap`, then in full) over `examples/roguelike`, `examples/breakout`
and every program in `tests/bench_programs`, and a search of their sources for `clear`,
`truncate`, `reset` and `remove_range`. Paths are under `examples/roguelike/game/src/` and
`tests/bench_programs/`.

| Elements built at | Container, cleared at | Placed | What the built rule misses | The pattern? |
|---|---|---|---|---|
| `frame/src/main.dz:166`, `:170` | `Renderer.m_commands`, `main.dz:90`, every frame | owner arena | nothing: built | covered |
| `frame_temps/src/main.dz:72` | local `labels` (`:106`), `:109`, every frame | home, `main`'s region | a local; filled by a lent function | no: the labels are short text, kept inline |
| `double_buffer/src/main.dz:82` to `:107` | `Queue.m_pending` (`:43`), `:61`, called at `:156` once a level | home | emptied by `take` (`:57`) | no: short text, and moved out each frame |
| `fixture.dz:339` to `:355` | `World.fixtures` (`world.dz:92`), `fixture.dz:327`, once a new level | home (`Box`); `:348` and `:350` heap (a `Chest` stored on one path, and its contents) | `pub`; `remove_at` (`fixture.dz:428`); `take` (`world.dz:418`); built in the struct's own method; nested (`chest.contents`) | no: once a level, and `leave_level` has moved the list out first |
| `world.dz:149`, `:443` | `World.actors` (`:61`), `:134` and `:434`, a level change | home; heap where moved on only some paths (`:149`, and alike in `shop.dz`, `allies.dz`, `band.dz`, `tactics.dz`, `console.dz`) | `pub`; a `SlotMap`; removed one by one (`:395`) | no: emptied one by one before the `clear` |
| `world.dz:160`, `:452` | `World.loot` (`:62`), `:135` and `:435`, a level change | home | `pub`; a `SlotMap`; removed one by one (`:413`) | no: the same |
| `save.dz:781` | `World.quests` (`world.dz:100`), `save.dz:779`, once a load | heap (moved out of `world` later) | `pub`; filled by a free function | no: once a load, and a quest's name is short text |

The other containers cleared in these programs hold nothing that allocates for each element:
`bricks` (breakout), `events` and `traps` (roguelike), `bands` (`Weak`s), `shots` and
`walls` (`game_frames`), `seen`, `counts`, `gone` and `sides` (`ecs_frames`), `particles`
(`frame_temps`), and `String`s cleared as text (`words`, the roguelike's `ui.line`).
`examples/box2d`'s `m_things` holds plain data too. `roguelike_frames` is the roguelike's
`game` package, so its rows are the same. The listing's other heap sites are not elements of
a container that is emptied all at once, and belong to
[T-0398](T-0398-fewer-heap-placements-corpus-heap-sites.md).

## Overlap

- [T-0398](T-0398-fewer-heap-placements-corpus-heap-sites.md) counts every heap site by
  reason. A container replaced as a whole (`grid = next`, `game_frames/src/main.dz:184`) is
  its two regions in turn, not this.
- [T-0139](T-0139-frame-regions-one-region-per-pass.md): a region for each pass of a loop.
  The probe's first two rows could be answered there or here.

## Open questions (the user's)

1. Is any of this worth building before a real program hits it?
2. Which owners: a `pub` field, a local, an owner reached through a reference or a field
   path, a generic struct, a caller in another module?
3. Which containers: `HashMap`, `HashSet`, `SlotMap`, `Deque`? What counts as emptied only
   all at once for each, when an `insert` may replace a value?
4. Should what a struct's own method builds, or a lent function, go into the arena too? That
   means a home that is the arena, read at run time.
5. Is a local cleared on every pass an arena question, or a region for each pass?
6. May a container that keeps an arena ever give its elements away (`take`, a move out)?
7. An element that owns containers of its own: is all of it in the one arena?
8. The questions set aside on 2026-11-18: an arena for each of many small owners, how to
   size one, a region shared by several containers.
9. Skipping the elements' drops on reset (a further 4 to 6% on `frame`, T-0120).
10. Does any answer need a decision file, or does §14.6's table already decide it?

## How it would be measured

- A program that hits the pattern comes first, as `frame` did for T-0120, with its C++ half.
  Patch it by hand to measure what an arena would gain (T-0120 has the method, written for
  the C++ backend).
- `python3 tools/bench_ab.py` over the whole suite (`--instructions` on Linux), its table put
  here, and `python3 tools/bench_pins.py` before a push.
- Judged by CLAUDE.md's memory-trade rule: no program worse; within a program up to 2% more
  peak for each 1% faster, never more than 10% or 4 MiB.
- Read every line of the diff of `dz_flow`'s
  `what_the_corpus_sends_out_of_a_region_is_pinned` snapshot.

## Where the code is

T-0120's table names the C++ backend, which is gone; this one is the C backend's.

| Piece | Where |
|---|---|
| Which fields keep an arena, and which methods push into them | `owner_arenas`, `OwnerArenas` in `crates/dz_flow/src/arenas.rs` |
| The caller's side, and why a value is refused | `arena_target`, `or_arena` in `crates/dz_flow/src/placement.rs` |
| The check that an arena site goes only into its container | `analyse_regions`, `arena_of`, `region_store` in `crates/dz_flow/src/ties/body.rs` |
| The arena | `crates/dz_project/src/std/memory/owner_arena.dz` |
| The hidden slot beside the field | `arena_slot`, `arena_fields`, `owner_arena_ptr`, `arena_fns` in `crates/dz_c/src/lib.rs` |
| The placement passed at a call, and the reset after `clear` | `arena_placement`, `arena_cleared` in `crates/dz_c/src/lower.rs` |
| Tests | `a_value_stored_into_a_list_emptied_all_at_once_goes_to_its_owners_arena` in `crates/dz_flow/tests/placement.rs`; `tests/run/owner_arena`; `tests/bench_programs/frame` |
