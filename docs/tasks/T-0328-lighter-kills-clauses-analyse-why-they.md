---
id: T-0328
title: "Lighter kills clauses: analyse why they grow and ripple, and propose what would make them lighter"
milestone: M20
status: open
kind: design
area: ownership
---

**An analysis, for a session of its own (the user's request, 2026-11-30).** Not to change the
language in that session: to measure, then lay out options for the user to decide, as
T-0137 did before D-0135.

**What was met.** Growing the roguelike ([T-0138](T-0138-game-ten-thousand-lines-test-ties.md))
to about 4,500 lines, the `kills` clause was the part of Dazzle most often in the way. Not
because it is wrong: it catches real uses of moved memory, and `dz fix` writes every clause.
The cost is reading and churn:

- **Clauses are long.** `World::act` reads `kills self.history@items, self.log@lines,
  self.actors@items, self.actors[*], self.loot@items, self.loot[*], self.shop, self.map,
  self.traps@items, self.scent@items, self.kept@items, self.kept[*]`, and `descend` almost
  the same. A signature becomes a wall of paths that says "most of the world" at length.
- **They ripple when a type grows.** Adding one field to `World` (`kept`, the levels kept
  while the player is away) changed `act`'s and `descend`'s clauses and the sim's `advance`,
  in another module (`tests/run/roguelike_sim`). Earlier, `world.shop` and `world.history`
  did the same, and a collapsed `kills self` broke when a field it did not kill was added
  (DZ0417 then; D-0135 made a clause the most a function may kill since).
- **`dz fix` collapses only sometimes.** T-0308 row 10 offers `kills world` where four or
  more paths cover everything the parameter owns; the sim's `advance` still got twelve paths,
  since `World` owns ties the body does not kill.
- **Most bodies already kill most of the world.** Over 2,500 to 4,600 lines, then a
  monster's memory and kept levels, no function that killed nothing began to: every changed
  clause was on a function that already killed nearly everything. So the precision a long
  clause buys a caller is small exactly where the clause is longest.

**Numbers to start from.** `python3 tools/clause_count.py examples/roguelike/game/src`
prints every function's clauses: 181 functions, 46 with a clause, at `ee16555`. T-0138's
"Growing it" sections have the counts after each feature.

**What the analysis should answer.**

1. Over the roguelike, `examples/ecs` and the other examples: how long are clauses, which
   functions carry the longest, and how often does a caller use the precision (a reference
   it keeps across the call, that a shorter clause would end)?
2. When a type gains a field, how many clauses change, and in how many modules?
3. Options, each with what it would cost in safety and in what callers can keep, for
   example:
   - inferring the clause of a module-private function, or one with no caller outside its
     module, so only `pub` signatures carry one;
   - a clause naming a parameter whole (`kills world`) whenever it covers most of what the
     parameter owns, with the caller then keeping less;
   - a named group of ties a type declares, so `act` says `kills self@state`;
   - the editor showing a clause collapsed, the source unchanged;
   - leaving clauses as they are, and making only `dz fix` and the help smarter.
4. A recommendation, as D-0135's was, for the user to decide. Any language change is a §21
   row and a decision.

**Where the code is.** The clause a body needs: `crates/dz_flow/src/ties/report.rs`
(`report`, `needed`, the four-paths collapse); the check itself, `crates/dz_flow/src/ties/
body.rs`; spec §6.7 and D-0135 (a clause is the most a function may kill), D-0137 (a path
goes on past a map's entries).
