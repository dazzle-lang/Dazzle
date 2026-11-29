---
id: T-0306
title: No kills clause is exact for a kill inside a SlotMap entry
milestone: M12
status: done
done: 2026-11-29
kind: bug
area: ownership
---

Found and fixed 2026-11-29, by the roguelike ([T-0138](T-0138-game-ten-thousand-lines-test-ties.md))
in its first thousand lines.

**What it was.** A function that changed memory an entity owns, through `SlotMap::get_mut`,
could not be written: no `kills` clause satisfied the check.

```dz
struct Bag {
    pub items: List<i32>
}

fn add(bags: &mut SlotMap<Bag>, k: Key<Bag>) {            // DZ0415: needs `kills bags[*]`
    let b = bags.get_mut(k) or return
    b.items.push(1)
}

fn add(bags: &mut SlotMap<Bag>, k: Key<Bag>) kills bags[*] {    // DZ0417: `bags[*]` is wider
    …                                                            // help: needs `kills bags[*]`
}

fn add(…) kills bags[*].items@items { … }                 // DZ0562: a path ends at the entries
```

`dz fix` applied the same fix on every run and never settled.

**Why it mattered.** Entities in a `SlotMap`, each owning a list, are what the primer
recommends for a game, and picking an item up into a pack is the first thing such a game
does. Nothing in `std`, the examples or the tests had an entity that owned memory changed in
place.

**Why it was that way.** §6.7: a type that can only be iterated is named whole at `[*]`, and
the path stops there. A clause's path stopped; the body's kill did not. `ties`, which turns
a place into the ties it names, lost the element's type at `[*]` and then kept the whole
longer place, `bags[*].items@items`, as one tie, so the clause's `bags[*]` covered it and
was not covered by it: too broad. The message printed both the same way, since printing
makes a place canonical.

**What was done.** Compiler work only. A place that goes on past entries with no type to
follow is the entries, named whole, as the clause is. It makes a body's kill coarser, never
finer, so nothing that was refused is accepted for a wrong reason: a reference into another
entry is still dead after the call. `tests/flow/entry_part_kill.dz` holds the three cases.
A `HashMap`'s value has the same trouble by another road: [T-0307](T-0307-no-kills-clause-exact-for-kill.md).

## Where the code is

| Piece | Location |
|---|---|
| A place's ties, cut at entries that can only be iterated | the `Step::Elements` arm of `ties` in `crates/dz_flow/src/ties.rs` |
| The cases | `tests/flow/entry_part_kill.dz` |
