---
id: D-0142
title: How to make kills clauses lighter: what dz fix writes, and whether private clauses are inferred
status: decided
revises: D-0135
---

**Decided: A with A+** (r183, 2026-11-30, by the user). `dz fix` and the `DZ0415` fix write
the parameter, `kills self`, once a clause would list four paths under it, and a reference
that dies at a call whose clause says more than its body kills is offered the narrower
clause. Not B: the user's view is that inferring clauses would not be a good option for the
language, so every function still says what it may kill. Not C. No program's meaning
changes. Spec: §6.7. Built in the same change
([T-0328](../tasks/T-0328-lighter-kills-clauses-analyse-why-they.md)).

**As built, where it says more than the proposal below.**

- *The guard.* A function used as a value keeps its exact clause. For a caller, `dz fix`
  does not look ahead: it collapses, and where a caller's reference then dies it takes the
  narrower clauses A+ offers, in the same run, but only over clauses it wrote itself in that
  run. A clause its author wrote is a promise and is only ever offered the change.
- *A+ follows calls.* Under a collapsed clause there are usually more, so what a body kills
  is found taking each function it calls at what *its* body kills, all the way down, and the
  offer narrows every one of them that says more than it kills. It is tried on the calling
  body first, and offered only where the reference then lives. A function that calls itself,
  a trait's or a `virtual` method, a C function and `std`'s are taken at their clauses.
- *A clause that already lists four paths is added to as it stands.* It was written that
  way, by its author or for a caller that needed it, and collapsing it again would only make
  that caller ask again.
- *What a reader of `kills self` loses* is given back by the editor: beside a clause that
  says more than its body kills, it shows what the body does kill
  ([T-0320](../tasks/T-0320-show-what-body-kills-where-its.md), built the same day, on the
  walk A+ makes).
- *The examples.* Their clauses of four paths or more were collapsed with
  `tools/clause_widen.py`: 26 clauses, in the roguelike, its sim and `examples/ecs`. The
  three changes of finding 3, made again, change 0, 0 and 1 clause.

**Where it stood: proposed 2026-11-30** from T-0328, the analysis the user asked for once
growing the roguelike ([T-0138](../tasks/T-0138-game-ten-thousand-lines-test-ties.md)) found
`kills` clauses the part of Dazzle most often in the way.

**The question.** Since [D-0135](D-0135-how-exact-kills-clause-must-be.md) a clause is the
most a function may kill, so `kills self` is already accepted wherever a longer clause is.
Yet `dz fix` writes the shortest *exact* clause, and that is what makes signatures long and
makes them change when a type grows. Should `dz fix` write something shorter, should private
functions' clauses be inferred, or should the language get a new way to name a group of
places?

## What was measured (at `9fb9432`)

Five programs: the roguelike (its game module, the window and `tests/run/roguelike_sim`),
`examples/ecs`, `examples/box2d`, `examples/sdl3` and `examples/breakout`, 6,893 lines, 329
functions. Each experiment ran on a copy, and the compiler was not changed.

1. **How long clauses are.** 69 `kills` clauses, 204 paths. 35 have one path. 26 have four
   or more, and those hold 150 of the 204 paths. The longest are all on functions that change
   the whole roguelike world: `act` 12 paths, the sim's `advance` 12, `descend` 11, `ascend`
   11, `leave_level` 9, `build_level` 8, `enter_kept` 8. Twelve more functions (`hurt`,
   `step`, `think`, `zap`, …) all carry the same four paths: `self.log@lines,
   self.actors@items, self.actors[*], self.loot@items`.

2. **How often a caller uses the precision.** Every clause was widened to the parameters its
   paths start at (`tools/clause_widen.py`, so `kills self.log@lines, self.actors[*]` became
   `kills self`), then the programs were checked. **There was no error in any of the five
   programs.** No caller in 6,893 lines holds a reference across a call that the exact clause
   kept alive. The same was done to the 24 programs in `tests/run` that have clauses (88
   clauses), which were written to exercise ties. The only refusals were three function
   values: a function stored in a variable whose function type names a narrower clause
   (`DZ0568`, twice in `method_values` and once in `homes_through_calls`). None of them is a
   reference held across a call. D-0135 measured the same on the roguelike alone, at 35
   clauses.

3. **What changes when a type grows.** Over the roguelike's history, an existing function's
   clause changed nine times. All nine came from a type gaining a field: `World`'s `shop`,
   `traps`, `history` and `kept`, and the hero's `launcher`. Every one was on a
   whole-world function (`build_level`, `act`, `descend`, the sim's `advance`) or on `take`.
   Two of the nine changes were in another module, the sim. In the same history, a function
   with no clause gained one from a change to its body exactly once: the window's
   `read_action`, which a new feature made start to kill `ui.wand`. Then three changes were
   made to the program as it is now, with `dz fix` writing every clause:

   | The change | Clauses today | Collapsed at four paths (A) | Every clause whole |
   |---|---|---|---|
   | A new field that the level functions reset (`notes`, cleared in `build_level`) | 4 changed, 2 modules | 0 | 0 |
   | A new field that a leaf function writes (`tally`, pushed in `hurt`) | 13 changed, 2 modules | 0 | 0 |
   | A function that killed nothing begins to (`look` pushes to `glimpses`) | 5 changed, 2 modules | 1, `look`'s own | 1, `look`'s own |

4. **Why `dz fix` wrote twelve paths and not `kills self`.** T-0308's collapse needs the
   paths to cover everything the parameter owns. `World` owns one tie that `act` never kills:
   `self.history[*]`, the payload of each recorded `Action`, which is a union. When `act` was
   made to kill that too, `dz fix` wrote `kills self`. So the "covers everything" condition
   fails over one tie that nothing points into.

5. **A tie that lists several fields joins their lifetimes.** `tie @level = names, scores`
   makes the two fields one tie, so a call that kills only `self.scores@items` also ends a
   view into `names` (`DZ0413`). This is right for a `HashMap`'s three arrays, which grow
   together. It means a named group of fields, for clauses to name, cannot be a `tie` as ties
   are today: it would be a new construct.

6. **Who can see the functions that carry clauses.** Of the game module's 43 clauses, 19 are
   on private functions (82 paths, including `descend`, `ascend`, `leave_level`,
   `enter_kept` and `build_level`). 22 are on `pub` functions that no other module calls (62
   paths). Two are on functions that another module calls: `act` (12 paths) and `Log::add`
   (1 path).

## The options

- **A. `dz fix` collapses a clause of four or more paths under one parameter to that
  parameter.** It writes `kills self`, `kills world` or `kills hero` whether or not the paths
  cover everything the parameter owns, and the `DZ0415` fix does the same. Shorter clauses
  are left exact. A program's meaning does not change: D-0135 already accepts these clauses.
  What changes is what `dz fix` writes, which D-0135 decided.
  - *Measured:* paths go from 204 to 80, and the longest clause left lists three paths. None
    of the nine changes in the roguelike's history would have happened. In the three changes
    above, only `look`'s own new clause would have been written.
  - *Cost:* a caller can no longer hold a reference across such a call into what the
    function leaves alone; this happened 0 times in 6,893 lines. A reader of `act` learns
    that it may kill the world, not which parts. The editor hint that shows what a body
    really kills ([T-0320](../tasks/T-0320-show-what-body-kills-where-its.md)) gives that
    back.
  - *Guard:* `dz fix` keeps the exact list where collapsing would refuse code it can see: a
    caller in the workspace holding such a reference, or a function type the function is
    stored in (the three `tests/run` cases).
- **A+. With A, precision on demand.** When a reference dies at a call whose clause is wider
  than its body, `DZ0413`'s help says so, and its fix narrows the callee's clause to what
  the body kills. A's cost is then paid only where it occurs, by one edit at that place.
  This is also no change to what a program means.
- **B. A private function's clause is inferred, not written.** Only `pub` signatures carry
  one, and the editor shows the inferred one as a hint. This is a language change: §6.7's
  "every function says it, private ones included" goes.
  - *Measured:* the game module goes from 43 written clauses to 24 (75 paths). Ripple from
    the three changes above: `notes` changes 1 clause (`act`), `tally` changes 10 (most of
    the functions involved are `pub`), `glimpses` changes 2. The remaining `pub` functions
    could be narrowed to `pub(module)` where no other module calls them; then each change
    above changes only `act`, and `act` is still twelve paths long.
  - *Cost:* no caller loses any precision, since inferred clauses are exact. A reader of a
    private call sees no clause in the source. A kill added deep in private code is reported
    at the first `pub` function above it, so the error has to explain the chain. Inference
    needs a fixed point over recursive private functions.
- **C. A named group a type declares**, for example `group @level = map, actors, loot,
  traps, shop, scent, kept`, so that `act` says `kills self@level, self.history@items,
  self.log@lines`. When a field is added to the group, the group's one line changes, not
  every signature. Finding 5 shows a `tie` cannot be this group. It would be a second kind of
  `@name`, one that does not join lifetimes, beside ties that do. What it keeps over `kills
  self` is precision that no measured caller uses.
- **D. The editor shows a long clause folded.** The source does not change. This helps
  reading and nothing else: diffs and the edits in other modules stay as they are. It costs
  no safety.
- **E. Leave clauses as they are, and make only `dz fix` and the help smarter.** A and A+
  are the concrete form of this.

**Not proposed:** a `&mut` parameter with no clause killing everything it reaches, as a C
function does. That would reverse "no clause kills nothing", and 35 of the 69 clauses have a
single path.

## The analysis's lean

**A with A+; D left to the editor work in T-0320; B and C not for now.**

- A removes every ripple that was measured, in the program's history and in the three
  changes above. It costs no caller anything in 6,893 lines. It needs no change to what a
  program means, because D-0135 already made `kills self` valid wherever a longer clause is.
  What was in the way was the tool insisting on the exact list, and its "covers everything"
  condition failing over one tie that nothing points into.
- A+ makes A's one cost recoverable at the place it would be paid, without returning to
  long clauses everywhere.
- B leaves most of the ripple where it is, because in a library most functions with clauses
  are `pub`. It gives up a principle of §6.7. Revisit it if, after A, short clauses on private
  helpers still change often.
- C adds a concept for precision that no measured caller uses.

**What deciding A and A+ would change.** D-0135's "`dz fix` writes the shortest exact clause
where none is written" (so the new decision `revises: D-0135`). §6.7's sentence on what `dz
fix` writes. The collapse condition in `crates/dz_flow/src/ties/report.rs` (the T-0308 rule
at `under.len() >= 4`), with the guard. `DZ0413`'s help and fix. A §21 row for the decision,
although no program's meaning changes. The roguelike's and the other examples' clauses
rewritten by `dz fix`.
