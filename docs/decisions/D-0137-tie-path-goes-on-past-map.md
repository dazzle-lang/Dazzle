---
id: D-0137
title: A tie path goes on past a map's entries
status: decided
revises: D-0135
---

**Decided: T-0314's B, and not its A** (r177, 2026-11-30, by the user). A tie path goes on
past a `SlotMap`'s or a `HashMap`'s entries into the part of an entry that can change, as it
does past a `List`'s elements: `kills world.actors[*].mind`. Writing a union's or an
optional's payload through a reference stays a kill a clause names. Spec: §6.7.

**Why.** The same program was accepted over a `List` of entities and refused over a
`SlotMap` or a `HashMap`: a view of one actor's name, held across a call that pushes to that
actor's effects. Over a `List` the callee says `kills w.actors[*].effects@items`; over a map
the path stopped at `w.actors[*]`, every actor's memory, so the name died with it, and the
precise clause was `DZ0562`. Safe code was refused for which container holds the entities,
and a `SlotMap` is how Dazzle means entities to be kept. The roguelike (T-0138) never held a
view of an actor's text across such a call, which is why it had not met this.

**What it decides.**

1. `[*]` of a type that can only be iterated names every entry whole, keys included, where a
   path ends at it: `remove` still `kills self@items, self[*]`.
2. A path that goes on past it reaches the type of the last place the type's `tie [*]`
   lists, which for `HashMap` (`tie [*] = m_keys[*], m_values[*]`) is its values, the part
   of an entry `get_mut` hands out. A `SlotMap`'s is its values too. A `HashSet`'s entries
   are its keys, which nothing changes in place: a path stops there (`DZ0562`).
3. **Not A.** Not writing a payload's kill (a `&mut` call ending any reference into a
   payload, whatever its clause) removed none of the roguelike's 35 clauses, and with B a
   payload write names only that payload, `world.actors[*].mind`, the precision A was after,
   without giving up a payload reference held across a call.

**What it changed in the roguelike**, its clauses rewritten by `dz fix`: five got narrower
(`afflict` from `world.actors[*]` to `world.actors[*].effects@items`, `drop_arrow` to
`world.loot[*].item.kind`), and it checks as before.
