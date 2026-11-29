---
id: T-0309
title: A String returned from inside a loop is placed by the proposer and refused by the region check
milestone: M22
status: done
done: 2026-11-29
kind: bug
area: ownership
---

Found 2026-11-29 by the roguelike's headless test
([T-0138](T-0138-game-ten-thousand-lines-test-ties.md)), through
`the_region_check_refuses_nothing_the_proposer_places_in_the_corpus`.

**What it is.** Placement has two halves that must agree: a proposer says where each value
goes, and the region check refuses a place that would not be safe, which sends the value to
the heap. A test holds that the check refuses nothing the proposer places, over every
program in the repository. This function breaks it, at each `return`:

```dz
fn broken(world: &World) -> String {
    for &a in world.actors.values() {
        if !world.map.walkable(a.at) {
            return format!("the {} stands in rock", a.name())    // placed, then refused:
        }                                                        // "made on every pass of a loop"
    }
    return String()                                              // agreed on
}
```

The text is made at most once, since the `return` leaves the loop. The proposer places it,
in its caller's result, and the check then refuses it as made on every pass. The program
is right either way: a refused place is the heap.

**Why it matters.** Not to a program's behaviour. A function that walks a list and returns
a message about the first thing wrong is ordinary, and each one costs a heap allocation the
compiler had meant to avoid; and the two halves disagreeing is how a real hole would first
show, so the test is worth keeping exact.

**Why it is this way.** Not looked into. Either the proposer should not place a value made
in a loop without asking what the check asks, or the check should see that a value which is
returned at once is made on one pass only. The caller here assigns the result to a local
inside a `while` loop (`fault = broken(&world)`), which may be where "every pass" comes
from, wrongly charged to the site inside `broken`.

**What it would take.** Compiler work only. The program above with any struct and list is
the case to add to `crates/dz_flow/tests/placement.rs`. `tests/run/roguelike_sim` first
had this function, with six such returns, and now returns static text so that the test
passes; put a `String` back there once this is fixed.

## Where the code is

| Piece | Location |
|---|---|
| The refusal | `Refusal::EveryPass` in `crates/dz_flow/src/placement.rs` (~2615), and the rule above it (~2027) |
| Whether a site may be made on every pass | `crates/dz_flow/src/ties/body.rs` (~2951) |
| The test | `the_region_check_refuses_nothing_the_proposer_places_in_the_corpus` in `crates/dz_flow/tests/placement.rs` |

**Done 2026-11-29.** The check was the one to change: `returned_at_once` in `crates/dz_flow/src/ties/body.rs` lets a site inside a loop keep its place when it is the value of a `return`, or a part of that value, with no `break` or `continue` under it that could make the value and stay in the loop. `tests/run/roguelike_sim` returns a `String` from inside its loops again, six of them, and the corpus test passes.
