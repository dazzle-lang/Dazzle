---
id: T-0307
title: No kills clause is exact for a kill inside a HashMap value
milestone: M12
status: done
done: 2026-11-29
kind: bug
area: ownership
---

Found 2026-11-29, writing the test for [T-0306](T-0306-no-kills-clause-exact-for-kill.md).

**What it is.** A function that changes memory a `HashMap`'s value owns, through `get_mut`,
cannot be given a `kills` clause: the one the compiler asks for is refused as never
happening, and asked for again.

```dz
struct Bag {
    pub names: List<i32>
}

fn add(bags: &mut HashMap<i32, Bag>) kills bags[*] {     // DZ0416: never kills `bags[*]`
    let b = bags.get_mut(&1) or return
    b.names.push(1)                                      // DZ0415: kills `bags[*]`, not in the clause
}
```

Both messages name `bags[*]`, and both say the body needs `kills bags[*]`.

**Why it matters.** A map from a name or an id to something that owns a list, changed in
place, is as common as a `SlotMap` of entities: an inventory by owner, the lines of a file
by name. Today it has to be taken out, changed and put back.

**Why it is this way.** Not looked into. It is not T-0306's road: that one lost the type at
`[*]` of a place that began with the parameter, and its fix does not reach this. A
`HashMap` keeps its values in `m_values`, tied with `m_hashes` and `m_keys` as one `@items`,
so the kill is likely written through that field and compared before it is made canonical,
while the clause's `bags[*]` is already canonical. Whether it failed the same way before
T-0306's change was not checked.

**What it would take.** Compiler work only. Start from the program above in
`tests/flow/entry_part_kill.dz`, where its case was taken out, and print the two places
`compare_ties` is given.

## Where the code is

| Piece | Location |
|---|---|
| A place's ties | `ties` and `collect_ties` in `crates/dz_flow/src/ties.rs` |
| The comparison | `compare_ties`, same file; called from `crates/dz_flow/src/ties/body.rs` (~994) |
| A map's ties | `tie @items`, `tie [*]` in `crates/dz_project/src/std/collections/hash_map.dz` |

**Done 2026-11-29.** It was `logical_result` in `crates/dz_flow/src/ties/body.rs`: a pointer a call returns `in self@items` is given its container's `[*]` as its target only where the container's element type is known and is what is returned, which an iterate-only type's never is. So `get_mut`'s result pointed at the map's storage, and a write through it was a kill of `bags.m_ctrl…names`, a place no clause names. A pointer or reference (not a slice or text) returned from the storage of a type that can only be iterated now points at its entries, `[*]`; T-0306's cut then makes the kill `bags[*]`. `tests/flow/entry_part_kill.dz` has the map's two cases.
