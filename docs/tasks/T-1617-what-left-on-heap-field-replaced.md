---
id: T-1617
title: "What is left on the heap: a field replaced in a loop, and values taken out of a container and moved on"
milestone: M22
status: open
kind: feature
area: ownership
filed: 2027-01-01
---

Split from T-0398 when its reason 5 was built. What is left of its reasons 1, 3 and 4:

| What | Where it shows | Why it is on the heap |
|---|---|---|
| A field replaced on every pass, or through a reference: `self.map = self.draft_level()` | `examples/roguelike/game/src/world.dz:133` | Two regions used in turn belong to a local of the body. A field's would be the struct's, and each value of it would carry two regions whether or not the field is ever replaced |
| A value taken out of a container and moved on | `save.dz`'s loading, `world.take_kept` | Where it goes next is not known where it is made |
| A container stored in a container that is stored in turn | `world.dz:152`'s `arrows` | One step of "goes where the container lives" is followed, not two |

None of them is where time was seen to go: T-0398 counted about 689 heap allocations in 2,000 turns of the roguelike
(2026-12-15). Take one up when a program shows it.

## Where the code is

| What | Where |
|---|---|
| The proposer: what an assignment, a push and a literal do with a value | `crates/dz_flow/src/placement/propose.rs`, `escapes.rs` (`in_turn`), `stored.rs` (`stored_target`) |
| The region check | `crates/dz_flow/src/ties/body/regions.rs` (`turned`, `region_assign`, `region_store`) |
| The two regions | `crates/dz_project/src/std/memory/turn_arena.dz`, `ScopeArena::empty`; `crates/dz_c/src/lower/regions.rs` (`open_turn`, `turn`) |
