---
id: T-0314
title: A payload's kill without a clause, and a tie path past a map's entries
milestone: none
status: open
kind: design
area: ownership
---

**Measured 2026-11-30, and left open when T-0137 was decided ([D-0135](../decisions/D-0135-how-exact-kills-clause-must-be.md), r174).** Not writing a payload's kill removed none of the roguelike's 35 clauses; eight lost one to three paths. Since r174 a clause may be wider than its body, so a long clause is no longer forced on anyone: `kills world` will do.

A proposal from the roguelike ([T-0138](T-0138-game-ten-thousand-lines-test-ties.md)),
2026-11-29, for the user to decide. To be decided with
[T-0137](T-0137-kills-clause-must-be-exact-so.md), since both change what a clause says.

**What it is.** Writing a tagged union or an optional through a reference is a kill
(§6.7: the variant may change, so every reference into the payload ends), and a kill is
named in the `kills` clause of every function on the way up.

```dz
fn take(hero: &mut Actor, slot: usize) -> Item in hero@home
    kills hero.wielded, hero.worn, hero.pack@items, hero.pack[*] {   // two `usize?` fields
    hero.wielded = none
    …
}

fn think(world: &mut World, who: Key<Actor>) kills …, world.actors[*], … {
    me.mind = Mind::Fleeing{}        // a monster changes its mind
}
```

A `SlotMap`'s entries are named whole, so the second reads as "kills everything every
actor owns", and every function from `step` to `act` carries it. In the roguelike eight of
fifteen clauses are the same four paths for this reason.

**Why it matters.** A state kept in an entity is the commonest thing in a game. The kill is
right; what it costs is that clauses stop telling a reader what they are for, which storage
may move or be freed, because nearly every function has one.

**Why it is this way.** A reference into a payload is wrong the moment the variant changes,
and dangles if the payload owned memory. The clause is how a caller holding one learns of
it (r82, D-0093's point 10).

**What it would take.** A language change: a `D-NNNN`, a §21 row. Two steps, apart:

- **A. A payload's kill is not written.** A call lent `&mut` to a value may change any
  variant in it, so a reference into a payload of that value ends at the call, whatever the
  callee's clause says, and no clause names a payload. What is lost: holding a payload
  reference across a call that can write the same value. The roguelike never does; it binds
  payloads by copy in a `switch`. Not checked: the cases in `tests/flow`, the scenarios of
  T-0107, and §22, where two calls at once are kept apart by what their clauses name.
- **B. A path goes on past a `SlotMap`'s or `HashMap`'s entries**, `world.actors[*].mind`,
  as it does past a `List`'s (which has `Index<usize>`). Smaller, and useful with or without
  A: a clause can then say which part of an entity dies. It needs the entries' type known
  to the tie check, which today only `Index<usize>` gives
  (`named_elements` in `crates/dz_check/src/ties.rs`); T-0306 and T-0307 cut a place at such
  entries because it is not.

The review's lean: B first, since it only adds precision. A after the roguelike has grown
and its clauses were counted again (`tools/clause_count.py`), and tried on the test corpus
before it is decided.
