---
id: D-0135
title: How exact a kills clause must be, and whether a payload's kill is written
status: decided
revised: r177 (D-0137), r183 (D-0142)
---

**Revised since, by r177 (D-0137):** T-0314 is decided: a tie path goes on past a map's entries (§6.7). **And by r183 (D-0142):** `dz fix` no longer writes the shortest exact clause where there would be four paths under one parameter; it writes the parameter, `kills self` (§6.7). The rest is the decision as it was made; the spec is what the language is now.

**Decided: A′, every clause may be wider than its body** (r174, 2026-11-30, by the user). A
`kills` clause is the most a function may kill, held one way: a kill it leaves out is still
`DZ0415`; a path the body never kills, or one wider than what dies, is accepted, and callers
are held to it. `DZ0416` and `DZ0417` are retired. `dz fix` writes the shortest exact clause
where none is written, and where one is written it adds the kill left out and keeps the rest.
Spec: §6.7. Built in the same change: [T-0137](../tasks/T-0137-kills-clause-must-be-exact-so.md).

**Not decided with it:** T-0314's two steps, which stay open (the lean below was "neither,
for now"), and `lends` (§22.12), which stays exact, as it was. The editor hint that would show
what a body kills where its clause says more is not built ([T-0320](../tasks/T-0320-show-what-body-kills-where-its.md)).

**Where it stood.** Proposed 2026-11-30 from [T-0137](../tasks/T-0137-kills-clause-must-be-exact-so.md)
and [T-0314](../tasks/T-0314-payload-kill-without-clause-tie-path.md), which
[T-0138](../tasks/T-0138-game-ten-thousand-lines-test-ties.md) said to decide together once
the roguelike had been counted.

**The question.** §6.7 holds a `kills` clause to its body both ways: a kill left out is
`DZ0415`, a path never killed `DZ0416`, one wider than what dies `DZ0417`. Should a clause
instead be the most a function may kill, as a trait method's already is? And should writing
a union or an optional through a reference stay a kill that clauses name (T-0314)?

## What the roguelike measured (4,600 lines, 167 functions)

Each was run on a copy of `examples/roguelike/game` and `tests/run/roguelike_sim`, with the
compiler changed behind an environment variable for the run and changed back after.

1. **Today.** 35 functions carry a `kills` clause, every one written by `dz fix`. Stripping
   them all and running `dz fix` writes the same 35 back. In growing the game from 2,500 to
   4,600 lines no body change rippled into a caller's signature; what did change signatures
   was `World` gaining fields: a collapsed `kills self` on `act` and `descend` (private), and
   on the sim's `advance` (another module), became `DZ0417` in bodies that had not changed.
2. **Every clause widened to the parameters it starts at**, with `DZ0417` off: `kills world`,
   `kills self`, `kills hero`, `kills out` in place of all 35. Then `dz fix` and `dz check`
   over the game, the sim and the window: **no error anywhere**. No caller in 4,600 lines
   holds a reference across a call that the exact clause kept alive. The sim's output is
   byte for byte `expected.txt`. Exactness bought this program nothing.
3. **A payload's write not counted as a kill** (T-0314 A), clauses stripped and rewritten by
   `dz fix`: **still 35 clauses**. Eight lose one to three paths (`hero.wielded`,
   `hero.worn`, `hero.launcher`, `world.shop`, `world.loot[*]`); `world.actors[*]` stays
   in every clause it was in, because actors own lists that the same functions change.

## The options

For how exact a clause is (T-0137):

- **A. A `pub` function's clause may be wider than its body**; private ones stay exact.
- **A′. Every clause may be wider than its body.** A clause is an upper bound, held one way:
  a body that kills more than it says is still `DZ0415`; `DZ0416` and `DZ0417` go. `dz fix`
  and the editor's fix still write the shortest exact clause, and the editor's hint shows
  what the body kills when the clause says more. Measured 2 says what callers lose here:
  nothing, in this program.
- **B. Private functions' clauses are inferred, not written**, shown as an inlay hint.
  Changes §6.7's "every function says it, private ones included".
- **C. A and B.**
- **D. Exact everywhere**, as today, with `dz fix` keeping the churn cheap.

For a payload (T-0314):

- **A. A payload's kill is not written**: a `&mut` call ends references into any payload of
  what it is lent, whatever its clause. Measured 3: it removes no clause.
- **B. A path goes on past a `SlotMap`'s or `HashMap`'s entries**, `world.actors[*].mind`.
  Adds precision only.
- **Neither, for now.**

## The review's lean

**A′, and neither for T-0314 for now.**

- A′ and not A: what broke in the roguelike was a private function as often as a `pub` one
  (`descend`), and the cost A′ was feared to have, references lost across calls that do not
  really kill them, measured zero. A clause then means what a trait method's already does
  (§6.7: an implementation "may name no more than the trait's"), one rule instead of two.
- What A′ keeps: "a change to a body never breaks a caller somewhere else without the
  signature changing too" still holds, since a body may never kill more than its clause.
  What it gives up: the editor hint and the written clause may differ, so a reader of a
  signature learns what may die, not what does.
- T-0314 A spares little (no clause, a few paths) for a real loss, a payload reference held
  across a call, and is untried on the `tests/flow` corpus. Once a clause may be `kills
  world`, a long clause is no longer forced on anyone, which was T-0314's complaint. B is
  precision that measured 2 says this program would not use.

**Also to settle with it.** A `lends` clause (§22.12) is held to its body the same way
(`DZ0426` for one never lent). Under A′ the same rule would let it be wider too, at the cost
of running more calls one after another; the lean is to keep `lends` exact until a threaded
program says otherwise.

**What deciding A′ changes.** §6.7's first bullet under "A `kills` clause" and the paragraph
on where there is no body; `DZ0416` and `DZ0417` retired (codes kept, never reused); `dz
fix`'s answer to a wider clause; a §21 row.
