---
id: T-0138
title: A game of ten thousand lines, to test ties and placement at scale
milestone: none
status: open
kind: feature
area: language
---

**In the 0.3 plan since 2026-11-29**, as its seventh part, ahead of M21 and M22
(`docs/tasks/README.md`). **The program is a roguelike**, the user's choice that day:
`examples/roguelike`, about 2,500 lines of the 10,000 so far.

## Where the code is

| Piece | Location |
|---|---|
| The rules, over `std` only: module `rogue` | `examples/roguelike/game/src/` — `world.dz` (the `World`, a turn), `combat.dz` (blows and poison), `ai.dz`, `pack.dz` (items and spells), `save.dz` (a game as text, and read back), `fov.dz`, `dungeon.dz`, `map.dz`, `actor.dz`, `item.dz`, `log.dz`, `rng.dz`, `point.dz` |
| An autopilot that knows only what the player has seen | `examples/roguelike/game/src/pilot.dz` |
| The window, with raylib | `examples/roguelike/src/main.dz` |
| Whole games played headless, the world checked after every turn; a game saved, read back and played on beside the one never put down | `tests/run/roguelike_sim/` |

## What it has found (2026-11-29, at 2,500 lines)

Written by someone with the primer and `dz api`, clauses left to `dz fix`.

**It ran right the first time it compiled.** Eight games by the autopilot, one of them won
after 1,868 turns, and no check of the world failed: nobody in rock, no two in one cell,
nothing worn that is not in the pack. No `unsafe` anywhere. Holding a `&mut Actor` while
reading the map, the random numbers and the player, which Rust refuses, is on every page of
`combat.dz` and `ai.dz` and cost nothing.

**Two bugs in the tie check**, both "no clause can be written":
[T-0306](T-0306-no-kills-clause-exact-for-kill.md), a kill inside a `SlotMap` entry, fixed,
and [T-0307](T-0307-no-kills-clause-exact-for-kill.md), the same in a `HashMap` value, fixed too.
An entity that owns a list was the first thing the game needed and nothing had tried it.

**For [T-0137](T-0137-kills-clause-must-be-exact-so.md), the clauses:**

- 15 of 110 functions carry a `kills` clause, 4 an `in`, 2 a `sends`, and one struct a
  `tie`. `dz fix` wrote every `kills` and `sends`; the `in`s and the `tie` were written by
  hand.
- Eight of the fifteen are the same four paths, `world.log@lines, world.actors@items,
  world.actors[*], world.loot@items`, in three orders: everything from `step` up to
  `run_monsters`. A clause that every function on the way shares tells a reader nothing,
  and it is what option A or B of T-0137 would spare writing.
- **Writing a union or an optional through a reference is a kill** (§6.7, the payload), so
  `me.mind = Mind::Fleeing{}` puts `world.actors[*]` in the clause of every function that
  can change a monster's mind, and `hero.wielded = none` puts `hero.wielded` in `take`'s.
  A state machine in an entity, the commonest thing in a game, is therefore always in the
  clause. Since a `SlotMap`'s entries are named whole, it reads as "kills everything every
  actor owns".
- **Ripples, counted from 2,000 lines to 2,500:** two features, poison and saved games,
  changed four bodies that had clauses (`hurt`, `use_item`, `act`, and `Actor` itself) and
  added seventeen functions. **No existing signature changed.** Three new functions took a
  clause (`wither` the shared four paths, two writers `kills out@text`). The reason is not
  comforting: the bodies that changed already killed nearly everything, so nothing was left
  to add. Ripples will show where a function that kills nothing starts to, and none did
  yet. Keep counting: `python3 tools/clause_count.py examples/roguelike/game/src` prints
  every function's clauses, to `diff` before and after a change.

**One disagreement inside placement**, harmless to the program:
[T-0309](T-0309-string-returned-from-inside-loop-placed.md), a `String` returned from
inside a loop, which the proposer places and the region check refuses. Fixed.

**An elided `in` is the widest one.** `hero_mut(&mut self) -> &mut Actor` tied the hero to
the whole world, so adding a line to the log ended it: seven `DZ0413`s, gone with `in
self.actors@items`. The default is safe and the message does not point at the cure
([T-0308](T-0308-dz-fix-writes-clauses-one-call.md), row 2).

**T-0123's rule, one argument per kill, refused nothing** in these 2,000 lines.

**Saved games (2,500 lines).** A game written as text and read back is the same text, and
the game read back plays on exactly as the one never put down, for 200 turns. Reading is
sixteen functions and two clauses. A wrong save is an `Error` that says what is wrong, and
the first one met was the writer's own bug: a `bool` written as `true` where a number was
read, reported as "`true` is not a number, on a `actor` line". Views held up: a line from
`Lines` kept while the next is read, and `split_once` halves, with no clause and no
complaint. `for c in text` over a `&str` was refused against §10.4
([T-0310](T-0310-for-c-in-text-refused-for.md), fixed).

**Smaller things:** T-0308's table.

## Next (left 2026-11-29, when the session stopped)

1. [T-0311](T-0311-land-roguelike-branch-one-commit-pull.md): the game and its fixes are on
   a local branch, pushed nowhere. Land it first.
2. [T-0312](T-0312-roguelike-under-sanitizers-its-memory-over.md): the game under the
   sanitizers, and its memory over a frame loop.
3. Grow it from 2,500 lines to about 5,000, choosing what makes a function that kills
   nothing begin to: ranged attacks with a target, shops, effects that last. Count the
   clauses before and after each (`tools/clause_count.py`).
4. Then decide [T-0137](T-0137-kills-clause-must-be-exact-so.md) and
   [T-0314](T-0314-payload-kill-without-clause-tie-path.md) together, from that count.

**Still to write, toward 10,000 lines:** more levels' worth of monsters and items with effects that last, ranged attacks
and targeting for the player, shops, a pack screen and a look command in the window, and a
replay of a game from its seed and its actions. Regions and peak memory over the frame loop
(T-0117, T-0139) and the build time (T-0012) have not been measured yet.

**What it is.** The largest Dazzle program is about 1,000 lines (`examples/sdl3`), and all
the examples together are about 3,100 (2026-11-29). Ties and placement were designed against scenarios
(T-0107) and checked on that corpus. Neither has met a program the size of a real game,
which is where their costs show:

- how often a `kills` clause changes when a body does ([T-0137](T-0137-kills-clause-must-be-exact-so.md));
- how often [T-0123](T-0123-call-may-reach-memory-it-kills.md)'s rule refuses code that is fine;
- how much `unsafe` real code needs, and where;
- what regions do to speed and peak memory over a whole frame loop
  ([T-0117](T-0117-memory-placed-by-compiler-regions-result.md),
  [T-0139](T-0139-frame-regions-one-region-per-pass.md));
- how long a build takes ([T-0012](T-0012-measure-compile-time-at-scale.md)).

**Why it matters.** It is the difference between a design that works on examples and a
language people can use. Every open question about the cost of ties is answered by this,
and no other way. It is also the "real program with a container of owning values cleared
each frame" that [T-0120](T-0120-owner-arenas-for-containers-cleared-all.md) waits for.

**What it would take.** A game of 10,000 lines or more, written the way Dazzle means to be
written: entities in a `SlotMap`, assets in `Rc`, per-frame scratch data, and a few C
libraries through `import cpp`. Whatever hurts is recorded as a task. Best done after
D-0094's call-site rule (T-0123), so it meets the rules as they will be.
